# The example netlists of ngspice

<!-- Written by tools/ngspice_examples.py; the causes are in tools/ngspice_examples.toml. -->

All 602 files in the examples and tests of ngspice 47 that end in `.cir`, `.sp`, `.net` or `.spice` or hold a script, also those
that are only parts of a netlist. "Runs" means that the program ends without an error message. Results agree when every signal that both
programs give differs by at most 1 % of its range, with edges at most 0.2 % of the simulated time apart, and both go on to the same time.
The first columns are for the netlist as it is. `examples/digital/digital_devices/*.cir`, `examples/probe/555-timer-2.cir`, `examples/soa/bjt-soa.cir`
are compared in the PSpice dialect of both programs, for which they are written.
What differs in general is in the [differences from ngspice](guide/differences-from-ngspice.md).

`just ngspice-examples run ngspice-47 --ngspice ngspice --results results.json` runs and compares them, and
`just ngspice-examples write --results results.json` writes this page. Numbers near the time limits change with the load of the machine.

## Counts

| Runs in | Netlists |
| --- | --- |
| both | 328 |
| Ohmic only | 91 |
| ngspice only | 35 |
| neither | 148 |

Of those that do not run, 9 reach the time limit in Ohmic and 14 in ngspice.

| Results | Meaning | Netlists |
| --- | --- | --- |
| agree | The results agree within 1 % | 237 |
| agree by hand | The results agree, compared in another way than by this tool | 11 |
| ngspice | They differ, and those of ngspice are wrong or less exact | 88 |
| both | They differ, and both are right: random numbers, oscillators, more than one solution | 53 |
| ohmic | They differ, and those of Ohmic are wrong or less exact | 7 |
| ohmic lacks | Ohmic does not have something, or finds no solution, and says so | 13 |
| ngspice lacks | ngspice gives no results: a missing file or model, another program, or a time limit | 136 |
| nothing | Neither has something to simulate: parts of netlists, and tests of messages | 57 |
| open | The cause is not known | 0 |

Each of these files counts, also where one netlist exists in several copies.

## Faults of Ohmic that this comparison has found

All of these are repaired, and the tables below show the results after that.

| Netlists | Fault |
| --- | --- |
| `examples/digital/digital_devices/counter.cir` | Between its thresholds an `adc_bridge` had no direction, so that a slow clock never counted |
| `examples/xspice/pll/test_vco.cir` | `meas ... max` of a spectrum joined the lines by straight lines of the real part: a frequency of 1 kHz instead of 878 MHz |
| `examples/xspice/pwm-osc/fmcw-dosc.cir`, `examples/xspice/d_lut/mult4bit.spi` | After `fft` and `linearize`, `eprvcd` knew no digital nodes, or showed levels of the evenly spaced times only |
| `examples/noise/baker-252-gain.cir` | `set sqrnoise` had no effect: densities came per root hertz instead of per hertz |
| `examples/inductive-systems/positive-definite-[124].cir` | Inductors whose couplings are not possible together gave no warning, also after `alter` in a script |
| `examples/TransmissionLines/ltra4_1_line.sp` | After a diode had lost its charge, its current swung between two values from step to step: 27.6 mV for 5 ns. Now it ends after three steps |
| `examples/TransmissionLines/cpl_ibm1.sp`, `examples/TransmissionLines/cpl_ibm1a.sp` | An open wire of a coupled line beside transistors was refused with "no unique solution" |
| `examples/xspice/table/table-model-mos-?d-[35].sp` | A ring that rested at its unstable balance did so without a word. Now there is a warning |

## examples/IHPOpenSourcePDK

| Netlist | Ohmic | ngspice | Results | Cause |
| --- | --- | --- | --- | --- |
| `19-stage-ro.cir` | no | no | ngspice lacks | A file that is not in the archive; Ohmic: cannot read `$PDK_ROOT/$PDK/libs.tech/ngspice/models/cornerMOSlv.lib`: No such file or directory (os error 2) |
| `c7552_ann_IHP.net` | no | no | ngspice lacks | A file that is not in the archive; Ohmic: cannot read `D:\\Spice_general\\IHP-Open-PDK\\ihp-sg13g2\\libs.tech\\ngspice\\models\\cornerMOSlv.lib`: No such file or directory (os error 2) |
| `nmos_pmos_PSP103.sp` | no | no | ngspice lacks | A file that is not in the archive; Ohmic: cannot read `D:\\Spice_general\\IHP-Open-PDK\\ihp-sg13g2\\libs.tech\\ngspice\\models\\cornerMOSlv.lib`: No such file or directory (os error 2) |

## examples/Monte_Carlo

| Netlist | Ohmic | ngspice | Results | Cause |
| --- | --- | --- | --- | --- |
| `MC_2_circ.sp` | no | no | nothing | A part of a netlist, a script without a circuit, or a test of messages |
| `MC_2_control.sp` | yes | yes | nothing | Loads a circuit from a path on a drive `D:` |
| `MC_ring.sp` | yes | no | both | Random transistors. 31 rings swing at 447 MHz on average in Ohmic and 444 MHz in ngspice, with a deviation of 16 and 15 MHz; the error of such a mean is 3 MHz |
| `MC_ring_ts.sp` | too slow | too slow | both | Random transistors. 31 rings swing at 80.0 MHz on average in Ohmic and 79.8 MHz in ngspice, with a deviation of 1.5 and 1.4 MHz; the error of such a mean is 0.3 MHz |
| `MonteCarlo.sp` | yes | yes | both | Random numbers. The distributions of `sunif`, `sgauss`, `agauss`, `gauss`, `aunif`, `unif`, `limit` and `trrandom` agree within the error of 800 to 4000 samples |
| `OpWien.sp` | yes | yes | both | Random numbers. The distributions of `sunif`, `sgauss`, `agauss`, `gauss`, `aunif`, `unif`, `limit` and `trrandom` agree within the error of 800 to 4000 samples |
| `mc_ring_circ.net` | no | no | nothing | A part of a netlist, a script without a circuit, or a test of messages |
| `mc_ring_lib_complete_actual.cir` | yes | no | both | Random transistors, those of `MC_ring_ts.sp`. 11 rings swing at 78.9 MHz on average in Ohmic and 79.7 MHz in ngspice; the error of such a mean is 0.3 MHz |
| `rand_numb_test.cir` | yes | yes | both | Random numbers. The distributions of `sunif`, `sgauss`, `agauss`, `gauss`, `aunif`, `unif`, `limit` and `trrandom` agree within the error of 800 to 4000 samples |

## examples/SkywaterOpenSourcePDK

| Netlist | Ohmic | ngspice | Results | Cause |
| --- | --- | --- | --- | --- |
| `c7552_ann_skywater.net` | no | no | ngspice lacks | A file that is not in the archive; Ohmic: cannot read `D:\\Spice_general\\open_pdks\\sky130\\sky130A\\libs.tech\\combined\\sky130.lib.spice`: No such file or directory (os error 2) |
| `skywater_inverter.net` | no | no | ngspice lacks | A file that is not in the archive; Ohmic: cannot read `D:\\Spice_general\\open_pdks\\sky130\\sky130A\\libs.tech\\combined\\sky130.lib.spice`: No such file or directory (os error 2) |

## examples/TransImpedanceAmp

| Netlist | Ohmic | ngspice | Results | Cause |
| --- | --- | --- | --- | --- |
| `output.net` | yes | yes | ngspice | Node `xu200.3` lies between two equal resistors of 5e11 ohms, so it is half of `v(11)`. In ngspice it is that only at the start, because their currents are below `abstol`; the same holds for others of 21 inner nodes. `v(vout2)` agrees within 0.2 %, and within 3e-5 with `reltol=1e-6` and steps of 5 ps |

## examples/TransmissionLines

| Netlist | Ohmic | ngspice | Results | Cause |
| --- | --- | --- | --- | --- |
| `URC-TM-SUB.cir` | yes | yes | agree |  |
| `cpl1_4_line.sp` | yes | yes | ngspice | Its line `cpl` is 3.3 mV of 7.3 mV off at `v(14)` against exact sections, Ohmic 1.6 mV |
| `cpl2_2_line.sp` | yes | yes | ngspice | Takes only 96 points and is 1.8 V off against exact sections; Ohmic agrees with them |
| `cpl3_4_line.sp` | yes | yes | ngspice | Its line `cpl` is 67 mV of 5 V off against the inverse Laplace transform at any tolerance, Ohmic 15 mV |
| `cpl4_txl_2_line.sp` | yes | yes | ngspice | Extra edges, and others up to 0.19 ns off even with `reltol=1e-4`. Ohmic is within 8 ps of exact sections |
| `cpl_ibm1.sp` | yes | yes | ngspice | The open wires start at 0 V, though without charge they have -0.261 and -0.150 V. The other waves are 37 mV of 0.57 V off against exact sections, in Ohmic 8 mV of 0.69 V |
| `cpl_ibm1a.sp` | yes | yes | ngspice | The open wires start at 0 V, though without charge they have -0.261 and -0.150 V. The other waves are 37 mV of 0.57 V off against exact sections, in Ohmic 8 mV of 0.69 V |
| `cpl_ibm2.sp` | yes | yes | ngspice | Its line `cpl` is 4.9 mV of 35 mV off against exact sections, Ohmic 0.6 mV |
| `cpl_ibm3.sp` | yes | yes | ngspice | Its line `cpl` is 0.25 V of 1 V off, and 0.03 V with `reltol=1e-4`; Ohmic 3 mV |
| `ltra1_1_line.sp` | yes | yes | ngspice | Its line `ltra` is 0.13 V off against exact sections, Ohmic 6.4 mV |
| `ltra1_4_line.sp` | yes | yes | ngspice | Its line `ltra` is 3.6 mV of 6.8 mV off at `v(14)`, Ohmic 0.12 mV |
| `ltra2_2_line.sp` | yes | yes | ngspice | Its line `ltra` is 0.21 V off against exact sections, and 0.06 V with `reltol=1e-4`; Ohmic 3.5 mV |
| `ltra3_2_line.sp` | yes | yes | ngspice | Its line `ltra` is 0.85 V of 5 V off against exact sections, even with `reltol=1e-4`; Ohmic agrees with them |
| `ltra4_1_line.sp` | yes | yes | ngspice | The steps of its line are too long: it misses edges, and others are 0.87 ns off. Ohmic is 0.19 ns off at the slowest, and 27 ps with `reltol=1e-4` |
| `ltra5_1_line.sp` | yes | yes | ngspice | Its line `ltra` is 95 mV of 1.8 V off against exact sections, Ohmic 25 mV of 5.2 V |
| `ltra6_2_line.sp` | yes | yes | ngspice | Eight edges at `v(x3.3)` where exact sections have four, and others up to 25 ps off. In Ohmic none is wrong, and all are within 25 ps, where ladders of 16 and 48 sections differ by 32 ps |
| `ltra7_4_line.sp` | yes | yes | ngspice | Its line `ltra` is 36 mV of 0.18 V off against exact sections, Ohmic 2 mV of 0.25 V |
| `txl1_1_line.sp` | yes | yes | ngspice | Its line `txl` is an approximation. Against the exact line it is 0.49 V of 5 V off, Ohmic 5 mV |
| `txl2_3_line.sp` | yes | yes | ngspice | Its line `txl` is an approximation. Against the exact line it is 1.8 V of 5 V off, Ohmic 0.01 V |
| `txl3_1_line.sp` | yes | yes | ngspice | The steps of its line are too long: extra edges, and others up to 1 ns off against exact sections, Ohmic 0.14 ns. With `reltol=1e-4` 68 and 27 ps |
| `txl4_1_line.sp` | yes | yes | ngspice | Its line `txl` is 0.41 V of 2.2 V off against exact sections, Ohmic 25 mV of 5.2 V |

## examples/cider

| Netlist | Ohmic | ngspice | Results | Cause |
| --- | --- | --- | --- | --- |
| `bicmos/bicmpd.cir` | yes | no | ngspice lacks | The device simulator CIDER is not compiled into this ngspice. Ohmic has it since; with a build that has it the results are compared in the [differences from ngspice](guide/differences-from-ngspice.md#devices-in-two-dimensions) |
| `bjt/astable.cir` | yes | no | ngspice lacks | The device simulator CIDER is not compiled into this ngspice. Ohmic has it since; with a build that has it the results are compared in the [differences from ngspice](guide/differences-from-ngspice.md#devices-in-two-dimensions) |
| `bjt/colposc.cir` | yes | no | ngspice lacks | The device simulator CIDER is not compiled into this ngspice. Ohmic has it since; with a build that has it the results are compared in the [differences from ngspice](guide/differences-from-ngspice.md#devices-in-two-dimensions) |
| `bjt/ecp.cir` | yes | no | ngspice lacks | The device simulator CIDER is not compiled into this ngspice. Ohmic has it since; with a build that has it the results are compared in the [differences from ngspice](guide/differences-from-ngspice.md#devices-in-two-dimensions) |
| `bjt/invchain.cir` | yes | no | ngspice lacks | The device simulator CIDER is not compiled into this ngspice. Ohmic has it since; with a build that has it the results are compared in the [differences from ngspice](guide/differences-from-ngspice.md#devices-in-two-dimensions) |
| `bjt/meclgate.cir` | yes | no | ngspice lacks | The device simulator CIDER is not compiled into this ngspice. Ohmic has it since; with a build that has it the results are compared in the [differences from ngspice](guide/differences-from-ngspice.md#devices-in-two-dimensions) |
| `bjt/pz.cir` | yes | no | ngspice lacks | The device simulator CIDER is not compiled into this ngspice. Ohmic has it since; with a build that has it the results are compared in the [differences from ngspice](guide/differences-from-ngspice.md#devices-in-two-dimensions) |
| `bjt/pz1.cir` | yes | no | ngspice lacks | The device simulator CIDER is not compiled into this ngspice. Ohmic has it since; with a build that has it the results are compared in the [differences from ngspice](guide/differences-from-ngspice.md#devices-in-two-dimensions) |
| `bjt/rtlinv.cir` | yes | no | ngspice lacks | The device simulator CIDER is not compiled into this ngspice. Ohmic has it since; with a build that has it the results are compared in the [differences from ngspice](guide/differences-from-ngspice.md#devices-in-two-dimensions) |
| `bjt/vco.cir` | yes | no | ngspice lacks | The device simulator CIDER is not compiled into this ngspice. Ohmic has it since; with a build that has it the results are compared in the [differences from ngspice](guide/differences-from-ngspice.md#devices-in-two-dimensions) |
| `cider-gnuplot/passq.cir` | no | no | ngspice lacks | The device simulator CIDER is not compiled into this ngspice. Ohmic has it since; with a build that has it the results are compared in the [differences from ngspice](guide/differences-from-ngspice.md#devices-in-two-dimensions) |
| `cider-gnuplot/passq1.cir` | no | no | ngspice lacks | The device simulator CIDER is not compiled into this ngspice. Ohmic has it since; with a build that has it the results are compared in the [differences from ngspice](guide/differences-from-ngspice.md#devices-in-two-dimensions) |
| `cider-gnuplot/winq.cir` | no | no | ngspice lacks | The device simulator CIDER is not compiled into this ngspice. Ohmic has it since; with a build that has it the results are compared in the [differences from ngspice](guide/differences-from-ngspice.md#devices-in-two-dimensions) |
| `cider-gnuplot/winq1.cir` | no | no | ngspice lacks | The device simulator CIDER is not compiled into this ngspice. Ohmic has it since; with a build that has it the results are compared in the [differences from ngspice](guide/differences-from-ngspice.md#devices-in-two-dimensions) |
| `diode/diode.cir` | yes | no | ngspice lacks | The device simulator CIDER is not compiled into this ngspice. Ohmic has it since; with a build that has it the results are compared in the [differences from ngspice](guide/differences-from-ngspice.md#devices-in-two-dimensions) |
| `diode/diotran.cir` | yes | no | ngspice lacks | The device simulator CIDER is not compiled into this ngspice. Ohmic has it since; with a build that has it the results are compared in the [differences from ngspice](guide/differences-from-ngspice.md#devices-in-two-dimensions) |
| `diode/pd1.cir` | yes | no | ngspice lacks | The device simulator CIDER is not compiled into this ngspice. Ohmic has it since; with a build that has it the results are compared in the [differences from ngspice](guide/differences-from-ngspice.md#devices-in-two-dimensions) |
| `diode/pindiode.cir` | yes | no | ngspice lacks | The device simulator CIDER is not compiled into this ngspice. Ohmic has it since; with a build that has it the results are compared in the [differences from ngspice](guide/differences-from-ngspice.md#devices-in-two-dimensions) |
| `jfet/jfet.cir` | yes | no | ngspice lacks | The device simulator CIDER is not compiled into this ngspice. Ohmic has it since; with a build that has it the results are compared in the [differences from ngspice](guide/differences-from-ngspice.md#devices-in-two-dimensions) |
| `mos/bootinv.cir` | yes | no | ngspice lacks | The device simulator CIDER is not compiled into this ngspice. Ohmic has it since; with a build that has it the results are compared in the [differences from ngspice](guide/differences-from-ngspice.md#devices-in-two-dimensions) |
| `mos/charge.cir` | yes | no | ngspice lacks | The device simulator CIDER is not compiled into this ngspice. Ohmic has it since; with a build that has it the results are compared in the [differences from ngspice](guide/differences-from-ngspice.md#devices-in-two-dimensions) |
| `mos/cmosinv.cir` | yes | no | ngspice lacks | The device simulator CIDER is not compiled into this ngspice. Ohmic has it since; with a build that has it the results are compared in the [differences from ngspice](guide/differences-from-ngspice.md#devices-in-two-dimensions) |
| `mos/nmosinv.cir` | yes | no | ngspice lacks | The device simulator CIDER is not compiled into this ngspice. Ohmic has it since; with a build that has it the results are compared in the [differences from ngspice](guide/differences-from-ngspice.md#devices-in-two-dimensions) |
| `mos/pass.cir` | yes | no | ngspice lacks | The device simulator CIDER is not compiled into this ngspice. Ohmic has it since; with a build that has it the results are compared in the [differences from ngspice](guide/differences-from-ngspice.md#devices-in-two-dimensions) |
| `mos/ringosc.cir` | too slow | no | ngspice lacks | The device simulator CIDER is not compiled into this ngspice. Ohmic has it since; with a build that has it the results are compared in the [differences from ngspice](guide/differences-from-ngspice.md#devices-in-two-dimensions) |
| `parallel/bicmpd.cir` | yes | no | ngspice lacks | The device simulator CIDER is not compiled into this ngspice. Ohmic has it since; with a build that has it the results are compared in the [differences from ngspice](guide/differences-from-ngspice.md#devices-in-two-dimensions) |
| `parallel/bicmpu.cir` | yes | no | ngspice lacks | The device simulator CIDER is not compiled into this ngspice. Ohmic has it since; with a build that has it the results are compared in the [differences from ngspice](guide/differences-from-ngspice.md#devices-in-two-dimensions) |
| `parallel/clkfeed.cir` | too slow | no | ngspice lacks | The device simulator CIDER is not compiled into this ngspice. Ohmic has it since; with a build that has it the results are compared in the [differences from ngspice](guide/differences-from-ngspice.md#devices-in-two-dimensions) |
| `parallel/cmosamp.cir` | too slow | no | ngspice lacks | The device simulator CIDER is not compiled into this ngspice. Ohmic has it since; with a build that has it the results are compared in the [differences from ngspice](guide/differences-from-ngspice.md#devices-in-two-dimensions) |
| `parallel/eclinv.cir` | yes | no | ngspice lacks | The device simulator CIDER is not compiled into this ngspice. Ohmic has it since; with a build that has it the results are compared in the [differences from ngspice](guide/differences-from-ngspice.md#devices-in-two-dimensions) |
| `parallel/ecpal.cir` | yes | no | ngspice lacks | The device simulator CIDER is not compiled into this ngspice. Ohmic has it since; with a build that has it the results are compared in the [differences from ngspice](guide/differences-from-ngspice.md#devices-in-two-dimensions) |
| `parallel/gmamp.cir` | yes | no | ngspice lacks | The device simulator CIDER is not compiled into this ngspice. Ohmic has it since; with a build that has it the results are compared in the [differences from ngspice](guide/differences-from-ngspice.md#devices-in-two-dimensions) |
| `parallel/latch.cir` | yes | no | ngspice lacks | The device simulator CIDER is not compiled into this ngspice. Ohmic has it since; with a build that has it the results are compared in the [differences from ngspice](guide/differences-from-ngspice.md#devices-in-two-dimensions) |
| `parallel/ppef.1d.cir` | yes | no | ngspice lacks | The device simulator CIDER is not compiled into this ngspice. Ohmic has it since; with a build that has it the results are compared in the [differences from ngspice](guide/differences-from-ngspice.md#devices-in-two-dimensions) |
| `parallel/ppef.2d.cir` | yes | no | ngspice lacks | The device simulator CIDER is not compiled into this ngspice. Ohmic has it since; with a build that has it the results are compared in the [differences from ngspice](guide/differences-from-ngspice.md#devices-in-two-dimensions) |
| `parallel/ringosc.1u.cir` | too slow | no | ngspice lacks | The device simulator CIDER is not compiled into this ngspice. Ohmic has it since; with a build that has it the results are compared in the [differences from ngspice](guide/differences-from-ngspice.md#devices-in-two-dimensions) |
| `parallel/ringosc.2u.cir` | too slow | no | ngspice lacks | The device simulator CIDER is not compiled into this ngspice. Ohmic has it since; with a build that has it the results are compared in the [differences from ngspice](guide/differences-from-ngspice.md#devices-in-two-dimensions) |
| `resistor/gaasres.cir` | yes | no | ngspice lacks | The device simulator CIDER is not compiled into this ngspice. Ohmic has it since; with a build that has it the results are compared in the [differences from ngspice](guide/differences-from-ngspice.md#devices-in-two-dimensions) |
| `resistor/sires.cir` | yes | no | ngspice lacks | The device simulator CIDER is not compiled into this ngspice. Ohmic has it since; with a build that has it the results are compared in the [differences from ngspice](guide/differences-from-ngspice.md#devices-in-two-dimensions) |
| `serial/astable.cir` | yes | no | ngspice lacks | The device simulator CIDER is not compiled into this ngspice. Ohmic has it since; with a build that has it the results are compared in the [differences from ngspice](guide/differences-from-ngspice.md#devices-in-two-dimensions) |
| `serial/charge.cir` | yes | no | ngspice lacks | The device simulator CIDER is not compiled into this ngspice. Ohmic has it since; with a build that has it the results are compared in the [differences from ngspice](guide/differences-from-ngspice.md#devices-in-two-dimensions) |
| `serial/colposc.cir` | yes | no | ngspice lacks | The device simulator CIDER is not compiled into this ngspice. Ohmic has it since; with a build that has it the results are compared in the [differences from ngspice](guide/differences-from-ngspice.md#devices-in-two-dimensions) |
| `serial/dbridge.cir` | yes | no | ngspice lacks | The device simulator CIDER is not compiled into this ngspice. Ohmic has it since; with a build that has it the results are compared in the [differences from ngspice](guide/differences-from-ngspice.md#devices-in-two-dimensions) |
| `serial/invchain.cir` | yes | no | ngspice lacks | The device simulator CIDER is not compiled into this ngspice. Ohmic has it since; with a build that has it the results are compared in the [differences from ngspice](guide/differences-from-ngspice.md#devices-in-two-dimensions) |
| `serial/meclgate.cir` | yes | no | ngspice lacks | The device simulator CIDER is not compiled into this ngspice. Ohmic has it since; with a build that has it the results are compared in the [differences from ngspice](guide/differences-from-ngspice.md#devices-in-two-dimensions) |
| `serial/nmosinv.cir` | yes | no | ngspice lacks | The device simulator CIDER is not compiled into this ngspice. Ohmic has it since; with a build that has it the results are compared in the [differences from ngspice](guide/differences-from-ngspice.md#devices-in-two-dimensions) |
| `serial/pass.cir` | yes | no | ngspice lacks | The device simulator CIDER is not compiled into this ngspice. Ohmic has it since; with a build that has it the results are compared in the [differences from ngspice](guide/differences-from-ngspice.md#devices-in-two-dimensions) |
| `serial/pullup.cir` | yes | no | ngspice lacks | The device simulator CIDER is not compiled into this ngspice. Ohmic has it since; with a build that has it the results are compared in the [differences from ngspice](guide/differences-from-ngspice.md#devices-in-two-dimensions) |
| `serial/recovery.cir` | yes | no | ngspice lacks | The device simulator CIDER is not compiled into this ngspice. Ohmic has it since; with a build that has it the results are compared in the [differences from ngspice](guide/differences-from-ngspice.md#devices-in-two-dimensions) |
| `serial/rtlinv.cir` | yes | no | ngspice lacks | The device simulator CIDER is not compiled into this ngspice. Ohmic has it since; with a build that has it the results are compared in the [differences from ngspice](guide/differences-from-ngspice.md#devices-in-two-dimensions) |
| `serial/vco.cir` | yes | no | ngspice lacks | The device simulator CIDER is not compiled into this ngspice. Ohmic has it since; with a build that has it the results are compared in the [differences from ngspice](guide/differences-from-ngspice.md#devices-in-two-dimensions) |
| `surfmob/Tbicmpd1.cir` | yes | no | ngspice lacks | The device simulator CIDER is not compiled into this ngspice. Ohmic has it since; with a build that has it the results are compared in the [differences from ngspice](guide/differences-from-ngspice.md#devices-in-two-dimensions) |
| `surfmob/Tbicmpd1xy.cir` | yes | no | ngspice lacks | The device simulator CIDER is not compiled into this ngspice. Ohmic has it since; with a build that has it the results are compared in the [differences from ngspice](guide/differences-from-ngspice.md#devices-in-two-dimensions) |
| `surfmob/Tbicmpu1.cir` | yes | no | ngspice lacks | The device simulator CIDER is not compiled into this ngspice. Ohmic has it since; with a build that has it the results are compared in the [differences from ngspice](guide/differences-from-ngspice.md#devices-in-two-dimensions) |
| `surfmob/Tbicmpu1xy.cir` | yes | no | ngspice lacks | The device simulator CIDER is not compiled into this ngspice. Ohmic has it since; with a build that has it the results are compared in the [differences from ngspice](guide/differences-from-ngspice.md#devices-in-two-dimensions) |
| `surfmob/cd4007n_200402idvg.net` | yes | no | ngspice lacks | The device simulator CIDER is not compiled into this ngspice. Ohmic has it since; with a build that has it the results are compared in the [differences from ngspice](guide/differences-from-ngspice.md#devices-in-two-dimensions) |
| `surfmob/cdxy.net` | yes | no | ngspice lacks | The device simulator CIDER is not compiled into this ngspice. Ohmic has it since; with a build that has it the results are compared in the [differences from ngspice](guide/differences-from-ngspice.md#devices-in-two-dimensions) |

## examples/control_structs

| Netlist | Ohmic | ngspice | Results | Cause |
| --- | --- | --- | --- | --- |
| `foreach_bjt_ft.sp` | yes | yes | agree |  |
| `if-batchmode.cir` | yes | yes | agree |  |
| `if-test-1.cir` | no | no | agree |  |
| `new-check-3.sp` | yes | yes | agree |  |
| `new-check-4.sp` | no | no | agree |  |
| `repeat3.sp` | no | no | nothing | A part of a netlist, a script without a circuit, or a test of messages |
| `s-param.cir` | yes | yes | agree |  |

## examples/ddt

| Netlist | Ohmic | ngspice | Results | Cause |
| --- | --- | --- | --- | --- |
| `ddt-test1.cir` | yes | yes | agree |  |
| `ddt-test2.cir` | yes | no | ngspice lacks | `if` is a statement there, so that `.func border(x) if (...)` is no function. Ohmic runs it |
| `ddt-test3.cir` | yes | yes | agree |  |

## examples/digital

| Netlist | Ohmic | ngspice | Results | Cause |
| --- | --- | --- | --- | --- |
| `adder_common.inc` | no | no | nothing | A part of a netlist without its library |
| `auto_bridge/adder_auto.cir` | yes | yes | agree |  |
| `auto_bridge/adder_bidi.cir` | yes | yes | ngspice | All outputs jump from 0 to 3 V at the start, though no input changes, and come back after 6.3 to 6.5 ns. After that both agree |
| `auto_bridge/adder_bidi2.cir` | yes | yes | ngspice | All outputs jump from 0 to 3 V at the start, though no input changes, and come back after 6.3 to 6.5 ns. After that both agree |
| `auto_bridge/adder_bidi3.cir` | yes | yes | ngspice | All outputs jump from 0 to 3 V at the start, though no input changes, and come back after 6.3 to 6.5 ns. After that both agree |
| `auto_bridge/adder_family.cir` | yes | yes | agree |  |
| `auto_bridge/shared_line.cir` | yes | yes | agree |  |
| `auto_bridge/vcc.cir` | yes | yes | ngspice | A bridge switches at the end of a time step instead of at the threshold |
| `compare/adder_Xspice.cir` | no | yes | ngspice | A bridge switches at the end of a time step: at 1.50 ns, where the ramp of the input and the delay give 1.333 ns, as in Ohmic. The levels are the same |
| `compare/adder_behav.cir` | yes | yes | agree |  |
| `compare/adder_bip.cir` | yes | yes | agree |  |
| `compare/adder_esource.cir` | yes | yes | agree |  |
| `compare/adder_mos.cir` | yes | yes | both | Time steps at steep edges: 1.4 % at `v(11)`. With `reltol=1e-5` both agree within 0.04 % |
| `digital_devices/7490a.cir` | no | yes | ngspice | One delay for all rules of a `PINDLY`, and the maximum where the typical one is missing. The logic is the same. Flip-flops start at 0 instead of unknown |
| `digital_devices/74f524.cir` | no | yes | ngspice | One delay for all rules of a `PINDLY`, and the maximum where the typical one is missing. The logic is the same. Flip-flops start at 0 instead of unknown |
| `digital_devices/behav-283-1.cir` | no | yes | agree |  |
| `digital_devices/behav-283.cir` | no | yes | ngspice | Pulses of 1 to 3 ps inside a `LOGICEXP`, of which ngspice makes gates with delays of 1 ps. Other levels agree |
| `digital_devices/behav-568.cir` | no | yes | ngspice | Pulses of 1 to 3 ps inside a `LOGICEXP`, of which ngspice makes gates with delays of 1 ps. Other levels agree |
| `digital_devices/behav-tristate-pulse.cir` | no | yes | ngspice | One delay for all rules of a `PINDLY`, and the maximum where the typical one is missing. The logic is the same. Flip-flops start at 0 instead of unknown |
| `digital_devices/behav-tristate.cir` | yes | yes | ngspice | One delay for all rules of a `PINDLY`, and the maximum where the typical one is missing. The logic is the same. Flip-flops start at 0 instead of unknown |
| `digital_devices/counter.cir` | no | yes | both | Both count the same. Flip-flops without a reset are unknown at the start in Ohmic, as in PSpice, and 0 in ngspice |
| `digital_devices/decoder.cir` | no | yes | ngspice | One delay for all rules of a `PINDLY`, and the maximum where the typical one is missing. The logic is the same. Flip-flops start at 0 instead of unknown |
| `digital_devices/encoder.cir` | no | yes | ngspice | One delay for all rules of a `PINDLY`, and the maximum where the typical one is missing. The logic is the same. Flip-flops start at 0 instead of unknown |
| `digital_devices/ex283.cir` | no | yes | agree |  |
| `digital_devices/ex4.cir` | yes | yes | agree |  |
| `digital_devices/ex5.cir` | yes | yes | ngspice | A stronger `d_source` against a weaker output gives an unknown level, and delays of flip-flops are 15 ns instead of the 8.3 ns of the model |
| `digital_devices/xspice_c4.cir` | yes | yes | both | Both count the same. Flip-flops without a reset are unknown at the start in Ohmic, as in PSpice, and 0 in ngspice |

## examples/hicum2

| Netlist | Ohmic | ngspice | Results | Cause |
| --- | --- | --- | --- | --- |
| `hic2_ft.sp` | yes | yes | agree |  |
| `hic2_gain.sp` | yes | yes | agree |  |
| `hic2_gum.sp` | yes | yes | agree |  |
| `hic2_gum_inv.sp` | yes | yes | agree |  |
| `hic2_noise.sp` | yes | yes | ngspice | The recombination in the base counts twice in the noise at the emitter, up to 30 % of that part; without it the rest agrees within 2 %, by which its `gm` is off. Beside this, noise of the currents through `gmin`, and with 10 frequencies per decade the total at the input is 8 % too large: with 640 it is that of Ohmic |
| `hic2_noise_I.sp` | no | yes | ngspice | The recombination in the base counts twice in the noise at the emitter, up to 30 % of that part; without it the rest agrees within 2 %, by which its `gm` is off. Beside this, noise of the currents through `gmin`, and with 10 frequencies per decade the total at the input is 8 % too large: with 640 it is that of Ohmic |
| `hic2_noise_V.sp` | no | yes | ngspice | The recombination in the base counts twice in the noise at the emitter, up to 30 % of that part; without it the rest agrees within 2 %, by which its `gm` is off. Beside this, noise of the currents through `gmin`, and with 10 frequencies per decade the total at the input is 8 % too large: with 640 it is that of Ohmic |
| `hic2_out.sp` | yes | yes | agree |  |
| `hic2_tran.sp` | yes | yes | agree |  |

## examples/inductive-systems

| Netlist | Ohmic | ngspice | Results | Cause |
| --- | --- | --- | --- | --- |
| `positive-definite-1.cir` | yes | yes | agree |  |
| `positive-definite-2.cir` | yes | yes | agree by hand | The operating point is zero in both, as nothing drives the inductors |
| `positive-definite-3.cir` | yes | yes | agree by hand | The operating point is zero in both, as nothing drives the inductors |
| `positive-definite-4.cir` | yes | yes | agree by hand | The operating point is zero in both, as nothing drives the inductors |

## examples/klu

| Netlist | Ohmic | ngspice | Results | Cause |
| --- | --- | --- | --- | --- |
| `Circuits/85/c1355/c1355.net` | yes | yes | agree |  |
| `Circuits/85/c1355/c1355_ann.net` | yes | yes | ohmic | Transistors at rest are not evaluated again, which moves voltages by up to 29 µV in the four of these circuits that were measured. That is more than 1 % of the range of nodes that never switch, and ngspice is closer there. With `bypass=0` all signals agree within 0.1 % |
| `Circuits/85/c1908/c1908.net` | yes | yes | agree |  |
| `Circuits/85/c1908/c1908_ann.net` | yes | too slow | agree |  |
| `Circuits/85/c2670/c2670.net` | yes | too slow | ohmic | Transistors at rest, as in `c432.net`, and steps of 1 ps, which the netlist sets, at edges of 100 ps. With `bypass=0` the worst signal is 1.1 % off; with steps of 0.25 ps all 2904 agreed within 0.03 % |
| `Circuits/85/c2670/c2670_ann.net` | yes | too slow | ohmic | Transistors at rest are not evaluated again, which moves voltages by up to 29 µV in the four of these circuits that were measured. That is more than 1 % of the range of nodes that never switch, and ngspice is closer there. With `bypass=0` all signals agree within 0.1 % |
| `Circuits/85/c3540/c3540.net` | yes | too slow | ohmic | Transistors at rest are not evaluated again, which moves voltages by up to 29 µV in the four of these circuits that were measured. That is more than 1 % of the range of nodes that never switch, and ngspice is closer there. With `bypass=0` all signals agree within 0.1 % |
| `Circuits/85/c3540/c3540_ann.net` | yes | too slow | agree |  |
| `Circuits/85/c432/c432.net` | yes | yes | ohmic | Transistors at rest are not evaluated again, which moves voltages by up to 29 µV in the four of these circuits that were measured. That is more than 1 % of the range of nodes that never switch, and ngspice is closer there. With `bypass=0` all signals agree within 0.1 % |
| `Circuits/85/c432/c432_ann.net` | yes | yes | ohmic | Transistors at rest are not evaluated again, which moves voltages by up to 29 µV in the four of these circuits that were measured. That is more than 1 % of the range of nodes that never switch, and ngspice is closer there. With `bypass=0` all signals agree within 0.1 % |
| `Circuits/85/c499/c499.net` | yes | yes | agree |  |
| `Circuits/85/c499/c499_ann.net` | yes | yes | agree |  |
| `Circuits/85/c5315/c5315.net` | too slow | too slow | agree |  |
| `Circuits/85/c5315/c5315_ann.net` | too slow | too slow | ngspice lacks | ngspice did not end within 30 minutes, so nothing was compared |
| `Circuits/85/c6288/c6288.net` | yes | too slow | agree |  |
| `Circuits/85/c6288/c6288_ann.net` | yes | too slow | agree |  |
| `Circuits/85/c7552/c7552.net` | too slow | too slow | ngspice lacks | ngspice did not end within 30 minutes, so nothing was compared |
| `Circuits/85/c880/c880.net` | yes | yes | agree |  |
| `Circuits/85/c880/c880_ann.net` | yes | yes | agree |  |

## examples/loops

| Netlist | Ohmic | ngspice | Results | Cause |
| --- | --- | --- | --- | --- |
| `instance-loop.cir` | yes | yes | agree |  |
| `loop-instance.cir` | yes | yes | agree |  |
| `loop-model.cir` | yes | yes | agree |  |
| `loop-param.cir` | yes | yes | agree |  |
| `loop_IfThenElse.cir` | no | no | nothing | A part of a netlist, a script without a circuit, or a test of messages |
| `loop_dowhile.cir` | no | no | nothing | A part of a netlist, a script without a circuit, or a test of messages |
| `loop_foreach.cir` | no | no | nothing | A part of a netlist, a script without a circuit, or a test of messages |
| `loop_repeat.cir` | no | no | nothing | A part of a netlist, a script without a circuit, or a test of messages |
| `loop_while.cir` | no | no | nothing | A part of a netlist, a script without a circuit, or a test of messages |

## examples/measure

| Netlist | Ohmic | ngspice | Results | Cause |
| --- | --- | --- | --- | --- |
| `buggy-meas-tran.sp` | no | no | agree by hand | Most of its measurements have mistakes on purpose, and Ohmic stops at them. The 18 correct ones agree within 4e-4, but for `avg`, which is wrong in ngspice |
| `func_cap.sp` | no | no | nothing | A part of a netlist, a script without a circuit, or a test of messages |
| `inv-meas-tran-auto.sp` | yes | no | ngspice | `autostop` ends the run at 2.13 ns, though `skew4` asks for the last fall of `v(out)`, which is at 3.44 ns and not at 1.44 ns. Ohmic goes on to 4 ns for it. Up to 2.13 ns both agree |
| `inv-meas-tran-control.sp` | yes | yes | agree |  |
| `inv-meas-tran.sp` | yes | no | agree |  |
| `meas_expression.cir` | yes | yes | agree |  |
| `mos-meas-dc-control-file.sp` | no | no | ohmic lacks | `alter` of the width to another bin of the model. It is an error message, and what follows has the old width |
| `mos-meas-dc-control.sp` | no | no | ohmic lacks | `alter` of the width to another bin of the model. It is an error message, and what follows has the old width |
| `mos-meas-dc.sp` | yes | no | agree |  |
| `rc-meas-ac-control.sp` | yes | yes | ngspice | `avg` and `integ` add up the wrong intervals; see the differences |
| `rc-meas-ac.sp` | yes | no | agree |  |
| `simple-meas-tran.sp` | no | no | ngspice | `avg` and `integ` add up the wrong intervals; see the differences |

## examples/memristor

| Netlist | Ohmic | ngspice | Results | Cause |
| --- | --- | --- | --- | --- |
| `memristor.sp` | yes | yes | agree |  |
| `memristor_x.sp` | yes | yes | ngspice | The memristor is off by 0.11 V of 4.2 V against its equation, Ohmic by 1.6 mV |

## examples/mos

| Netlist | Ohmic | ngspice | Results | Cause |
| --- | --- | --- | --- | --- |
| `adder_mos.cir` | yes | yes | both | Time steps at steep edges: 1.4 % at `v(11)`. With `reltol=1e-5` both agree within 0.04 % |
| `nmos_out_BSIM330_plainwrite.sp` | yes | yes | agree |  |
| `nmos_out_BSIM330_svg.sp` | no | yes | agree |  |
| `nmos_pmos_BSIM330.sp` | yes | yes | agree |  |
| `nmos_pmos_BSIM482.sp` | yes | yes | agree |  |
| `nmos_pmos_drainresistor.sp` | yes | yes | agree |  |
| `nmos_pmos_plotting.sp` | yes | yes | agree |  |
| `ro-meas.cir` | yes | yes | both | The ring swings up from rounding errors at its balance, in Ohmic one and a half periods later. The periods are 505.09 ps in both |
| `ro_17_4.cir` | yes | yes | both | Steps of an oscillator: its phase. The periods are 2.2027 and 2.1987 ns, and 2.1662 and 2.1660 ns with `reltol=1e-5` |

## examples/noise

| Netlist | Ohmic | ngspice | Results | Cause |
| --- | --- | --- | --- | --- |
| `baker-252-gain.cir` | yes | yes | agree |  |
| `bipolar-noise.cir` | yes | yes | ngspice | `inoise_total` is not the integral of its own spectrum; see the differences. The spectra agree |
| `resdiv.cir` | yes | yes | ngspice | `inoise_total` is not the integral of its own spectrum; see the differences. The spectra agree |
| `resdiv_gain.cir` | yes | yes | ngspice | `inoise_total` is not the integral of its own spectrum; see the differences. The spectra agree |

## examples/numparam

| Netlist | Ohmic | ngspice | Results | Cause |
| --- | --- | --- | --- | --- |
| `param-example.cir` | no | no | nothing | A part of a netlist, a script without a circuit, or a test of messages |
| `pintest.cir` | yes | yes | ngspice | Breakdown of a diode: 0.24 V more than the current `ibv` at `bv` gives. By hand 7.9647 V, as in Ohmic |
| `strings.cir` | yes | yes | agree |  |
| `vector_param.cir` | yes | yes | ngspice | A bridge switches at the end of a time step: at 145.6 us, where the sine passes 0.71 V at 125.65 us, as in Ohmic |

## examples/optran

| Netlist | Ohmic | ngspice | Results | Cause |
| --- | --- | --- | --- | --- |
| `HiPass3opamps_optran.cir` | yes | no | ngspice lacks | A file that is not in the archive |
| `TLV6001-test.cir` | yes | yes | agree |  |
| `TLV9002-test.cir` | yes | yes | agree |  |

## examples/osdi

| Netlist | Ohmic | ngspice | Results | Cause |
| --- | --- | --- | --- | --- |
| `README` | no | no | ngspice lacks | A model from a compiled file that is not in the archive |
| `bsimbulk/bsimbulk_inverter.sp` | no | no | ngspice lacks | A model from a compiled file that is not in the archive |
| `bsimbulk/bsimbulk_inverter_batch.sp` | no | no | ngspice lacks | A model from a compiled file that is not in the archive |
| `bsimbulk/bsimbulk_ro.sp` | no | no | ngspice lacks | A model from a compiled file that is not in the archive |
| `bsimbulk/c7552_ann_bsimbulk.net` | no | no | ngspice lacks | A model from a compiled file that is not in the archive |
| `bsimbulk/netlist_mod_nmos.sp` | no | no | ngspice lacks | A model from a compiled file that is not in the archive |
| `bsimbulk/netlist_mod_pmos.sp` | no | no | ngspice lacks | A model from a compiled file that is not in the archive |
| `bsimbulk/nmos_pmos_BSIMBULK.sp` | no | no | ngspice lacks | A model from a compiled file that is not in the archive |
| `bsimbulk-local/bsimbulk_inverter.sp` | no | no | ngspice lacks | A model from a compiled file that is not in the archive |
| `bsimbulk-local/bsimbulk_ro.sp` | no | no | ngspice lacks | A model from a compiled file that is not in the archive |
| `bsimbulk-local/c7552_ann_bsimbulk.net` | no | no | ngspice lacks | A model from a compiled file that is not in the archive |
| `bsimbulk-local/netlist_mod_nmos.sp` | no | no | ngspice lacks | A model from a compiled file that is not in the archive |
| `bsimbulk-local/netlist_mod_pmos.sp` | no | no | ngspice lacks | A model from a compiled file that is not in the archive |
| `bsimbulk-local/nmos_pmos_BSIMBULK.sp` | no | no | ngspice lacks | A model from a compiled file that is not in the archive |
| `bsimcmg/inverter_ro.sp` | no | no | ngspice lacks | A model from a compiled file that is not in the archive |
| `bsimcmg/inverter_transient.sp` | no | no | ngspice lacks | A model from a compiled file that is not in the archive |
| `bsimcmg/netlist_nmos.sp` | no | no | ngspice lacks | A model from a compiled file that is not in the archive |
| `bsimcmg/netlist_pmos.sp` | no | no | ngspice lacks | A model from a compiled file that is not in the archive |
| `bsimcmg/ringosc_17stg.sp` | no | no | ngspice lacks | A model from a compiled file that is not in the archive |
| `bsimcmg/simple_inverter_dc.sp` | no | no | ngspice lacks | A model from a compiled file that is not in the archive |
| `hicuml0/DFF_Y_ECL_HICUM.sp` | no | no | ngspice lacks | A model from a compiled file that is not in the archive |
| `hicuml0/DFF_Y_ECL_VBIC.sp` | yes | yes | both | The latch has three operating points, `v(q)` of 0, -0.130 and -0.261 V, in both. ngspice starts at the unstable one, Ohmic at a stable one. After 0.4 ns they agree |
| `hicuml0/ECL-OR.cir` | no | no | ngspice lacks | A model from a compiled file that is not in the archive |
| `hicuml0/ECL-RO-5.cir` | no | no | ngspice lacks | A model from a compiled file that is not in the archive |
| `hicuml0/bip_subsmod.sp` | yes | yes | agree |  |
| `hicuml0/hic0_gum.sp` | no | no | ngspice lacks | A model from a compiled file that is not in the archive |
| `hicuml0/hic0_out.sp` | no | no | ngspice lacks | A model from a compiled file that is not in the archive |
| `hicuml0/vbic_out.sp` | yes | yes | agree |  |
| `mextram/mex_gum.sp` | no | no | ngspice lacks | A model from a compiled file that is not in the archive |
| `mextram/mex_out.sp` | no | no | ngspice lacks | A model from a compiled file that is not in the archive |
| `mixed-models/bb-psp_ro.sp` | no | no | ngspice lacks | A model from a compiled file that is not in the archive |
| `mixed-models/bsimbulk_inverter.sp` | no | no | ngspice lacks | A model from a compiled file that is not in the archive |
| `mixed-models/psp_inverter.sp` | no | no | ngspice lacks | A model from a compiled file that is not in the archive |
| `noise/resdiv.cir` | no | no | ngspice lacks | A model from a compiled file that is not in the archive |
| `psp103/c7552_ann_psp.net` | no | no | ngspice lacks | A model from a compiled file that is not in the archive |
| `psp103/nmos_pmos_PSP.sp` | no | no | ngspice lacks | A model from a compiled file that is not in the archive |
| `psp103/psp_inverter.sp` | no | no | ngspice lacks | A model from a compiled file that is not in the archive |
| `psp103/psp_out_nmos_nm.sp` | no | no | ngspice lacks | A model from a compiled file that is not in the archive |
| `psp103/psp_out_pmos_nm.sp` | no | no | ngspice lacks | A model from a compiled file that is not in the archive |
| `psp103/psp_ro.sp` | no | no | ngspice lacks | A model from a compiled file that is not in the archive |
| `psp103/psp_transfer.sp` | no | no | ngspice lacks | A model from a compiled file that is not in the archive |
| `r2_cmc/res_r2_cmc.cir` | no | no | ngspice lacks | A model from a compiled file that is not in the archive |

## examples/p-to-n-examples

| Netlist | Ohmic | ngspice | Results | Cause |
| --- | --- | --- | --- | --- |
| `555-timer-2.cir` | yes | no | nothing | A part of a netlist, a script without a circuit, or a test of messages |
| `MOS1_out.cir` | yes | yes | agree |  |
| `OP_MCP6041.cir` | yes | yes | ngspice | Rounds the corners of tables: the limiter `GD51` passes 93 nA at -94 uV, where its table has 1e-14 A |
| `Optimos_out.cir` | no | no | ngspice lacks | A file that is not in the archive; Ohmic: cannot read `OptiMOS5_30V_PSpice.lib`: No such file or directory (os error 2) |
| `aswitch-pswitch.cir` | yes | yes | agree |  |
| `logic.cir` | yes | yes | agree |  |
| `op-test-adi.cir` | yes | yes | ohmic | After a corner the current of a source in the model swings about the right value from step to step, by the trapezoidal rule: 5 % of its range, and ngspice is closer. With `reltol=1e-5` Ohmic is right with 1044 points, while ngspice needs 341 087 and swings in other currents |
| `op-test.cir` | yes | yes | both | Steps of an oscillator: its phase. With `reltol=1e-5` in both the curves agree within 1 % |
| `relax_osc_st.cir` | no | no | ngspice lacks | A file that is not in the archive; Ohmic: cannot read `Opamps_Comparators_ST.lib`: No such file or directory (os error 2) |
| `remcirc-test.cir` | no | no | nothing | Script commands without an analysis |
| `switch-oscillators.cir` | yes | yes | both | Steps of an oscillator: its phase. With `reltol=1e-5` in both the curves agree within 1 % |
| `switch-oscillators_inc.cir` | yes | yes | both | Steps of an oscillator: its phase. With `reltol=1e-5` the voltages meet, and spikes of the supply current differ by 3 % |

## examples/plot

| Netlist | Ohmic | ngspice | Results | Cause |
| --- | --- | --- | --- | --- |
| `combplot.cir` | no | no | nothing | Script commands without an analysis |
| `inv-chain-pyplot.cir` | yes | yes | both | Time steps at the spikes of the supply current: 5.3e-2 of it, and 1.2e-2 with `reltol=1e-5` in both |
| `test-small-plot.cir` | no | no | nothing | A part of a netlist, a script without a circuit, or a test of messages |

## examples/probe

| Netlist | Ohmic | ngspice | Results | Cause |
| --- | --- | --- | --- | --- |
| `555-timer-2.cir` | no | no | both | Time steps of an oscillator. With `reltol=1e-5` the curves agree within 8e-5 |
| `Dual-NMOS-amp.cir` | yes | no | ngspice | Finds no operating point and stops after 26 ms of 10 s |
| `F5TurboV2-Probe.cir` | yes | yes | agree |  |
| `ac-test.cir` | yes | yes | agree |  |
| `cntrl-sources.cir` | yes | yes | agree |  |
| `mos-test.cir` | yes | yes | agree |  |
| `probe-i-dev.cir` | yes | yes | agree |  |
| `switches-manual-p92.cir` | yes | yes | agree |  |

## examples/pss

| Netlist | Ohmic | ngspice | Results | Cause |
| --- | --- | --- | --- | --- |
| `19-nand-ro-IHP_ctrl.cir` | no | no | ngspice lacks | A file that is not in the archive; Ohmic: cannot read `$PDK_ROOT/$PDK/libs.tech/ngspice/models/cornerMOSlv.lib`: No such file or directory (os error 2) |
| `colpitt_osc_pss.cir` | yes | no | ngspice lacks | `.pss` is not compiled into this ngspice. With `.tran` the periods agree within 1e-4, and with that of `.pss` in Ohmic |
| `colpitt_osc_pss_ctrl.cir` | yes | yes | both | `dbv3` is the floor of a spectrum in decibels. The oscillation itself agrees within 0.8 %, and `pss` is no command of the ngspice here |
| `compl_cross_quad_osc_pss.cir` | no | no | ngspice lacks | `.pss` is not compiled into this ngspice, and Ohmic wants the name of a node in it, not `1`. With `.tran` the periods agree within 5e-4 for `reltol=1e-5` |
| `compl_cross_quad_osc_pss_ctrl.cir` | no | yes | agree |  |
| `hartley_osc_pss.cir` | yes | no | ngspice lacks | `.pss` is not compiled into this ngspice. With `.tran` the periods agree within 1e-4, and with that of `.pss` in Ohmic |
| `hartley_osc_pss_ctrl.cir` | no | no | agree |  |
| `ring_osc_pss.cir` | no | no | ngspice lacks | `.pss` is not compiled into this ngspice, and Ohmic wants the name of a node in it, not `1`. With `.tran` the periods agree within 5e-4 for `reltol=1e-5` |
| `ring_osc_pss_ctrl.cir` | yes | yes | agree |  |
| `vackar_osc_pss.cir` | no | no | ngspice lacks | `.pss` is not compiled into this ngspice. There is no steady state to find: in `.tran` of both the swing falls from 10.0 to 9.2 V in 0.4 ms |
| `vackar_osc_pss_ctrl.cir` | no | yes | agree |  |
| `vdp_osc_pss.cir` | no | no | ngspice lacks | `.pss` is not compiled into this ngspice, and Ohmic wants the name of a node in it, not `1`. With `.tran` the periods agree within 5e-4 for `reltol=1e-5` |
| `vdp_osc_pss_ctrl.cir` | no | no | agree |  |

## examples/shared

| Netlist | Ohmic | ngspice | Results | Cause |
| --- | --- | --- | --- | --- |
| `t.cir` | yes | no | nothing | Needs a program that uses ngspice as a library and gives it the values of a source |

## examples/snapshot

| Netlist | Ohmic | ngspice | Results | Cause |
| --- | --- | --- | --- | --- |
| `adder_mos.cir` | no | yes | both | Time steps at steep edges. With `reltol=1e-5` or steps of a fifth both agree within 1 % |
| `adder_mos_circ.cir` | yes | no | both | Time steps at steep edges. With `reltol=1e-5` or steps of a fifth both agree within 1 % |
| `adder_snload.script` | no | no | ngspice lacks | Needs a state that another run saved, and a folder on a drive `D:`. The two programs keep such states in different formats |

## examples/soa

| Netlist | Ohmic | ngspice | Results | Cause |
| --- | --- | --- | --- | --- |
| `bjt-soa.cir` | no | no | ohmic lacks | A lone `.00` in a model card is an error. Without it both agree within 9e-4 |
| `diode-soa-sh.cir` | yes | yes | agree |  |
| `diode-soa-simple.cir` | yes | yes | agree |  |
| `nic_soa.cir` | yes | yes | both | Time steps at steep edges. With `reltol=1e-5` or steps of a fifth both agree within 1 % |

## examples/soi

| Netlist | Ohmic | ngspice | Results | Cause |
| --- | --- | --- | --- | --- |
| `Inv_chain.sp` | yes | yes | both | With the trapezoidal rule the currents of the supplies swing from step to step after a corner, in both programs. The voltages agree. With `method=gear` and steps of 0.05 ps the currents of `inv_tr.sp` agree to four digits, too |
| `inv_dc.sp` | yes | yes | agree |  |
| `inv_tr.sp` | yes | yes | both | With the trapezoidal rule the currents of the supplies swing from step to step after a corner, in both programs. The voltages agree. With `method=gear` and steps of 0.05 ps the currents of `inv_tr.sp` agree to four digits, too |
| `ring51_40.sp` | yes | yes | agree |  |

## examples/sp

| Netlist | Ohmic | ngspice | Results | Cause |
| --- | --- | --- | --- | --- |
| `Tschebyschef-LP.cir` | yes | yes | agree |  |
| `file.cir` | yes | yes | agree |  |
| `filter.sp` | yes | yes | ngspice | Joins real and imaginary parts between the rows of a frequency table. Decibels and phase, as in PSpice, are nearer to the filter behind the table |
| `sp1.cir` | yes | yes | agree |  |
| `sp2.cir` | yes | yes | agree |  |
| `sp3.cir` | yes | yes | agree |  |
| `sp4.cir` | yes | yes | agree |  |

## examples/svg

| Netlist | Ohmic | ngspice | Results | Cause |
| --- | --- | --- | --- | --- |
| `nmos_out_BSIM330_png.sp` | no | yes | agree |  |
| `nmos_out_BSIM330_ps.sp` | no | yes | agree |  |
| `nmos_out_BSIM330_svg-2.sp` | no | yes | agree |  |
| `nmos_out_BSIM330_svg.sp` | no | yes | agree |  |
| `nmos_out_BSIM330_various.sp` | no | yes | agree |  |

## examples/tclspice

| Netlist | Ohmic | ngspice | Results | Cause |
| --- | --- | --- | --- | --- |
| `tcl/diffpair.cir` | yes | no | ngspice | `.sens` by `area`, `bf`, `rb` and `temp` contradicts its own operating points: 0.135 instead of 4.685 for `area`. Those of Ohmic agree with them |
| `tcl-testbench1/capa.cir` | no | no | nothing | A part of a netlist, a script without a circuit, or a test of messages |
| `tcl-testbench1/testCapa.cir` | no | no | nothing | A part of a netlist, a script without a circuit, or a test of messages |
| `tcl-testbench2/example.cir` | no | no | nothing | A part of a netlist, a script without a circuit, or a test of messages |
| `tcl-testbench3/FB14.cir` | no | no | nothing | A part of a netlist, a script without a circuit, or a test of messages |
| `tcl-testbench4/example.cir` | yes | no | ngspice | A travelling wave oscillator with `nqsmod=1`, whose drift term ngspice divides by a wrong number. The period is 230.3 ps in Ohmic and 222.7 ps in ngspice; without `nqsmod` both have 242.2 ps |

## examples/transient-noise

| Netlist | Ohmic | ngspice | Results | Cause |
| --- | --- | --- | --- | --- |
| `noi-ring51-demo.cir` | yes | yes | both | Random noise in two of its runs. Those without noise agree within 3e-4 |
| `noi-sc-tr.cir` | yes | yes | both | Random noise. The effective values, the slopes of the spectra and the times of random telegraph noise agree within the error of the samples |
| `noise_vnoi.cir` | yes | yes | both | Random noise. The effective values, the slopes of the spectra and the times of random telegraph noise agree within the error of the samples |
| `rts-1.cir` | yes | yes | both | Random noise. The effective values, the slopes of the spectra and the times of random telegraph noise agree within the error of the samples |
| `shot_ng.cir` | yes | yes | both | Random noise. The effective values, the slopes of the spectra and the times of random telegraph noise agree within the error of the samples |
| `simple-noise.cir` | yes | yes | both | Random noise. The effective values, the slopes of the spectra and the times of random telegraph noise agree within the error of the samples |

## examples/utf-8

| Netlist | Ohmic | ngspice | Results | Cause |
| --- | --- | --- | --- | --- |
| `стекло/ext-ascii-1.cir` | no | no | nothing | A test of how a file is refused that is not in UTF-8 |
| `стекло/ext-ascii-2.cir` | no | no | nothing | A test of how a file is refused that is not in UTF-8 |
| `стекло/ext-utf8-2.cir` | no | no | nothing | A part of a netlist, a script without a circuit, or a test of messages |
| `стекло/ext-utf8-3.cir` | no | no | nothing | A part of a netlist, a script without a circuit, or a test of messages |
| `стекло/ext-utf8-c.cir` | no | no | nothing | A part of a netlist, a script without a circuit, or a test of messages |
| `стекло/ext-utf8-c2.cir` | no | no | nothing | A part of a netlist, a script without a circuit, or a test of messages |
| `стекло/ext-utf8-c4.cir` | no | no | nothing | A part of a netlist, a script without a circuit, or a test of messages |
| `стекло/ext-utf8-cyg2.cir` | no | no | nothing | A part of a netlist, a script without a circuit, or a test of messages |
| `стекло/os_compiled.sp` | no | no | nothing | A part of a netlist, a script without a circuit, or a test of messages |
| `стекло/있어요/adder_mos.cir` | yes | no | nothing | A part of a netlist, a script without a circuit, or a test of messages |
| `стекло/있어요/adder_mos3.cir` | yes | no | nothing | A part of a netlist, a script without a circuit, or a test of messages |
| `стекло/있어요/ext-utf8-1.cir` | no | no | nothing | A part of a netlist, a script without a circuit, or a test of messages |
| `стекло/있어요/ext-utf8-2-있어요.cir` | no | no | nothing | A part of a netlist, a script without a circuit, or a test of messages |
| `стекло/있어요/ext-utf8-2.cir` | no | no | nothing | A part of a netlist, a script without a circuit, or a test of messages |
| `стекло/있어요/ext-utf8-3.cir` | no | no | nothing | A part of a netlist, a script without a circuit, or a test of messages |
| `стекло/있어요/ext-utf8-4.cir` | no | no | nothing | A part of a netlist, a script without a circuit, or a test of messages |
| `стекло/있어요/utf-8-inv.cir` | no | no | agree by hand | The second line is part of the title and no comment, so both refuse it. With a `*` before it both agree within 0.2 % |
| `стекло/있어요/utf-8-inv_w.cir` | no | no | agree by hand | The second line is part of the title and no comment, so both refuse it. With a `*` before it both agree within 0.2 % |

## examples/various

| Netlist | Ohmic | ngspice | Results | Cause |
| --- | --- | --- | --- | --- |
| `3d_loop.sp` | yes | yes | agree |  |
| `FFT_Leakage.cir` | yes | yes | agree |  |
| `FFT_tests.cir` | no | no | nothing | A part of a netlist, a script without a circuit, or a test of messages |
| `RKM-C-1.cir` | no | no | nothing | Values such as `4k7` for `ngbehavior=lt`, and no analysis. The capacitances mean the same in the LTspice dialect of Ohmic |
| `RKM-R-1.cir` | no | no | nothing | Values such as `4k7` for `ngbehavior=lt`, and no analysis. In that dialect Ohmic refuses `4R7`, `R47` and `4L7` |
| `agauss_test.cir` | no | no | nothing | A part of a netlist, a script without a circuit, or a test of messages |
| `alterparam.sp` | yes | yes | agree |  |
| `atanh.sp` | yes | yes | agree |  |
| `bjt_ac_par.sp` | yes | yes | agree |  |
| `bjtnoise.cir` | yes | yes | ngspice | `inoise_total` is not the integral of its own spectrum; see the differences. The spectra agree |
| `compose-examples.cir` | no | no | nothing | A test of the message for a wrong `compose`, which both give |
| `cutout1.cir` | yes | yes | ngspice | `cutout` up to a time after the end leaves out the last point, at 10 ms. The others agree |
| `dc_loop.sp` | yes | yes | agree |  |
| `diode_ac_par.sp` | yes | yes | agree |  |
| `gain_stage.cir` | yes | yes | agree |  |
| `i(xxx)_tests.cir` | no | no | ngspice lacks | A file that is not in the archive; Ohmic: cannot read `modelcard.nmos`: No such file or directory (os error 2) |
| `integrate1.cir` | yes | yes | ngspice | `avg` and `integ` add up the wrong intervals; see the differences |
| `model-name-check.cir` | no | no | nothing | A test of names for models without an analysis; one of them is wrong on purpose |
| `mtimeavg_test.cir` | yes | yes | both | Random noise. Its effective value is 16.2 nV in Ohmic and 16.3 nV in ngspice, and behind the four filters 6.1, 4.5, 3.1 and 1.7 nV against 6.4, 4.3, 2.9 and 1.8 nV |
| `param_sweep.cir` | yes | yes | agree |  |
| `res-value-options.cir` | no | no | nothing | Values such as `4k7` for `ngbehavior=lt`, and no analysis. In that dialect Ohmic refuses `4R7`, `R47` and `4L7` |
| `roessler-attractor.cir` | yes | yes | both | Chaos. Against the exact solution Ohmic is off by 2.2e-3 after 140 s and ngspice by 2.7e-2; after 200 s nothing agrees but the averages |
| `tmp-noise-2.cir` | yes | yes | agree |  |
| `tmp-noise.cir` | yes | yes | agree |  |
| `todo-temper-3.cir` | yes | yes | agree |  |
| `transformers1.cir` | yes | yes | agree |  |
| `v-i-sources-am-ffm.cir` | yes | yes | both | Time steps at steep edges. With `reltol=1e-5` or steps of a fifth both agree within 1 % |

## examples/vbic

| Netlist | Ohmic | ngspice | Results | Cause |
| --- | --- | --- | --- | --- |
| `DFF_Y_ECL.sp` | yes | yes | both | The latch has three operating points, `v(q)` of 0, -0.130 and -0.261 V, in both. ngspice starts at the unstable one, Ohmic at a stable one. After 0.4 ns they agree |
| `npn_ft.sp` | yes | yes | agree |  |
| `npn_gum.sp` | yes | yes | agree |  |
| `npn_out.sp` | yes | yes | agree |  |
| `npn_out_qs.sp` | yes | yes | agree |  |
| `self-heat.sp` | yes | yes | agree |  |
| `vbic99_dc.sp` | yes | yes | agree |  |
| `vbic99_tran.sp` | yes | yes | both | Time steps at the short pulses of the substrate current. With `reltol=1e-5` both agree within 0.8 % |
| `vbic_ac_par.sp` | yes | yes | ngspice | The conductance `gm` of the model is off, against slopes of its own direct currents; those of Ohmic agree within 0.2 % |

## examples/vdmos

| Netlist | Ohmic | ngspice | Results | Cause |
| --- | --- | --- | --- | --- |
| `100W.sp` | yes | yes | agree by hand | The fundamental is 40.21827 V in Ohmic and 40.21828 V in ngspice. What differs is the phase of harmonics near zero |
| `100W_wingspread.sp` | yes | yes | agree |  |
| `IXTH80N20L-IXTH48P20P-quasisat.sp` | yes | yes | agree |  |
| `IXTP6N100D2-cap.sp` | yes | yes | agree |  |
| `IXTP6N100D2-n-weak-inv.sp` | yes | yes | agree |  |
| `VDMOS-DIO.sp` | yes | yes | agree |  |
| `crss_coss_ciss.sp` | yes | yes | agree |  |
| `dcdc.sp` | yes | yes | both | Steps of up to 5 ns, which the netlist sets, at edges that need shorter ones: 22 % at `i(b2)` and 3 % at `v(cx)`. With steps of 0.1 ns and `reltol=1e-5` both agree within 0.9 % over the first 0.1 ms, where each of them is 18 % off its own results with 5 ns |
| `inv_vdmos.sp` | yes | yes | both | Time steps at steep edges. With `reltol=1e-5` or steps of a fifth both agree within 1 % |
| `mtriode_nch.sp` | yes | yes | agree |  |
| `ro_11_vdmos.sp` | yes | yes | agree |  |
| `self-heating.sp` | yes | yes | agree |  |
| `soa_chk.sp` | yes | yes | agree |  |
| `theta_nch.sp` | yes | yes | agree |  |
| `vdmos-out.sp` | yes | yes | agree |  |
| `vdmos-out_ir_mtr.sp` | yes | yes | agree |  |
| `vdmosp-out-mtr.sp` | yes | yes | agree |  |
| `vdmosp-out.sp` | yes | yes | agree |  |

## examples/wave

| Netlist | Ohmic | ngspice | Results | Cause |
| --- | --- | --- | --- | --- |
| `jimi_fuzz-snd.cir` | no | no | ngspice lacks | This ngspice is built without files of sound; Ohmic: `file` is neither a number nor a parameter |
| `jimi_fuzz.cir` | yes | yes | both | Time steps at steep edges. With `reltol=1e-5` or steps of a fifth both agree within 1 % |
| `rcfilter.cir` | no | no | ngspice lacks | This ngspice is built without files of sound; Ohmic: `file` is neither a number nor a parameter |
| `rcsim.cir` | yes | yes | agree |  |
| `sndtst.cir` | no | no | ngspice lacks | This ngspice is built without files of sound; Ohmic: `file` is neither a number nor a parameter |

## examples/xspice

| Netlist | Ohmic | ngspice | Results | Cause |
| --- | --- | --- | --- | --- |
| `d_lut/mult4bit.spi` | yes | yes | ngspice | Steps over the edge of an input, from 550.00 to 552.81 us, and misses the 40 ns in which the level is unknown |
| `d_process/checks.cir` | no | no | ngspice lacks | A model from a compiled file that is not in the archive; Ohmic: the model type `d_process` is not supported: it starts another program, which Ohmic never does for a netlist |
| `d_process/prog-pipes.cir` | no | no | ngspice lacks | A model from a compiled file that is not in the archive; Ohmic: the model type `d_process` is not supported: it starts another program, which Ohmic never does for a netlist |
| `d_process/prog1-4.cir` | no | no | ngspice lacks | A model from a compiled file that is not in the archive; Ohmic: the model type `d_process` is not supported: it starts another program, which Ohmic never does for a netlist |
| `d_source/PWMexample.net` | yes | yes | agree |  |
| `d_source/d_source.cir` | yes | yes | agree |  |
| `delay/analog-delay1.cir` | yes | yes | agree |  |
| `delta-sigma/count-latch-dac.cir` | no | no | nothing | A part of a netlist, a script without a circuit, or a test of messages |
| `delta-sigma/counter-test.cir` | yes | yes | agree |  |
| `delta-sigma/delta-sigma-1.cir` | yes | yes | agree |  |
| `delta-sigma/mod1-ct-test.cir` | yes | yes | ngspice | The delay behind the clock varies from 3.5 to 4.5 ns. Of 24990 bits 3000 differ from an exact calculation, in Ohmic 36 |
| `delta-sigma/mod1-ct.cir` | no | no | nothing | A part of a netlist, a script without a circuit, or a test of messages |
| `filesource/filesource_variants.cir` | yes | yes | agree |  |
| `filesource/simple-filesource.cir` | yes | yes | agree |  |
| `filesource/subckt-filesource.cir` | yes | yes | agree |  |
| `ghdl/555.cir` | no | yes | ohmic lacks | the model type `d_cosim` is not supported: it loads machine code, which Ohmic never does for a netlist; `.hdl "file.v"` and an `N` element read the Verilog ... |
| `ghdl/adc.cir` | no | yes | ohmic lacks | the model type `d_cosim` is not supported: it loads machine code, which Ohmic never does for a netlist; `.hdl "file.v"` and an `N` element read the Verilog ... |
| `ghdl/mc.cir` | no | yes | ohmic lacks | the model type `d_cosim` is not supported: it loads machine code, which Ohmic never does for a netlist; `.hdl "file.v"` and an `N` element read the Verilog ... |
| `ghdl/pwm.cir` | no | yes | ohmic lacks | the model type `d_cosim` is not supported: it loads machine code, which Ohmic never does for a netlist; `.hdl "file.v"` and an `N` element read the Verilog ... |
| `icarus_verilog/555.cir` | no | no | ngspice lacks | A library that a Verilog compiler builds from a file, and that is not in the archive. Ohmic does not have `d_cosim` |
| `icarus_verilog/adc.cir` | no | no | ngspice lacks | A library that a Verilog compiler builds from a file, and that is not in the archive. Ohmic does not have `d_cosim` |
| `icarus_verilog/delay.cir` | no | no | ngspice lacks | A library that a Verilog compiler builds from a file, and that is not in the archive. Ohmic does not have `d_cosim` |
| `icarus_verilog/pwm.cir` | no | no | ngspice lacks | A library that a Verilog compiler builds from a file, and that is not in the archive. Ohmic does not have `d_cosim` |
| `noise/noise_gain.cir` | yes | yes | agree |  |
| `noise/ota_noise_test1.cir` | yes | yes | agree |  |
| `pll/f-p-det-d-sub.cir` | no | no | nothing | A part of a netlist, a script without a circuit, or a test of messages |
| `pll/loop-filter-2.cir` | no | no | nothing | A part of a netlist, a script without a circuit, or a test of messages |
| `pll/loop-filter.cir` | no | no | nothing | A part of a netlist, a script without a circuit, or a test of messages |
| `pll/pll-digital-iplot.cir` | yes | no | ngspice | Stops after 23.7 us of the transient analysis: "timestep too small". Up to there both agree within 1 % |
| `pll/pll-xspice-fstep.cir` | yes | yes | agree |  |
| `pll/pll-xspice.cir` | yes | no | ngspice | Stops after 23.7 us of the transient analysis: "timestep too small". Up to there both agree within 1 % |
| `pll/shared-pll-xspice.cir` | no | no | nothing | A part of a netlist, a script without a circuit, or a test of messages |
| `pll/test-f-p-det.cir` | yes | yes | ngspice | A bridge switches at the end of a time step: 50 ps after the threshold in steps of 100 ps. The logic is the same |
| `pll/test_vco.cir` | no | yes | agree |  |
| `pll/vco_sub.cir` | no | no | nothing | A part of a netlist, a script without a circuit, or a test of messages |
| `pll/vco_sub_new.cir` | no | no | nothing | A part of a netlist, a script without a circuit, or a test of messages |
| `pwm-osc/fmcw-dosc.cir` | yes | yes | ngspice | The edges of `d_osc` are up to half a period off. In Ohmic they are at the phase of the integrated frequency |
| `pwm-osc/pwm-sin.cir` | yes | yes | ngspice | The edges of `d_pwm` are up to 236 ns of 833 ns off against its formula, those of Ohmic 0 |
| `see/CMOSComparator/Fig27_12_see.sp` | yes | yes | both | Time steps at steep edges. With `reltol=1e-5` or steps of a fifth both agree within 1 % |
| `see/CMOSOpAmp/CMOS-OP1.cir` | yes | yes | both | Time steps at steep edges. With `reltol=1e-5` or steps of a fifth both agree within 1 % |
| `see/ihp_inverter_set.net` | no | no | ngspice lacks | A file that is not in the archive; Ohmic: cannot read `D:\\Spice_general\\IHP-Open-PDK\\ihp-sg13g2\\libs.tech\\ngspice\\models\\cornerMOSlv.lib`: No such file or directory (os error 2) |
| `see/ihp_simple_sram_seegen.net` | no | no | ngspice lacks | A file that is not in the archive; Ohmic: cannot read `D:\\Spice_general\\IHP-Open-PDK\\ihp-sg13g2\\libs.tech\\ngspice\\models\\cornerMOSlv.lib`: No such file or directory (os error 2) |
| `see/ihp_simple_sram_seegen_ctrl.net` | no | no | ngspice lacks | A file that is not in the archive; Ohmic: cannot read `D:\\Spice_general\\IHP-Open-PDK\\ihp-sg13g2\\libs.tech\\ngspice\\models\\cornerMOSlv.lib`: No such file or directory (os error 2) |
| `see/ihp_simple_sram_seegen_subckt.net` | no | no | ngspice lacks | A file that is not in the archive; Ohmic: cannot read `D:\\Spice_general\\IHP-Open-PDK\\ihp-sg13g2\\libs.tech\\ngspice\\models\\cornerMOSlv.lib`: No such file or directory (os error 2) |
| `see/ihp_simple_sram_seegen_subckt_vary.net` | no | no | ngspice lacks | A file that is not in the archive; Ohmic: cannot read `D:\\Spice_general\\IHP-Open-PDK\\ihp-sg13g2\\libs.tech\\ngspice\\models\\cornerMOSlv.lib`: No such file or directory (os error 2) |
| `see/ihp_simple_sram_set.net` | no | no | ngspice lacks | A file that is not in the archive; Ohmic: cannot read `D:\\Spice_general\\IHP-Open-PDK\\ihp-sg13g2\\libs.tech\\ngspice\\models\\cornerMOSlv.lib`: No such file or directory (os error 2) |
| `see/ihp_two_inverters_set.net` | no | no | ngspice lacks | A file that is not in the archive; Ohmic: cannot read `D:\\Spice_general\\IHP-Open-PDK\\ihp-sg13g2\\libs.tech\\ngspice\\models\\cornerMOSlv.lib`: No such file or directory (os error 2) |
| `see/repeat_loop_seegen.net` | yes | yes | agree |  |
| `see/seegen_cm1.cir` | yes | yes | agree |  |
| `see/set1.cir` | yes | yes | agree |  |
| `state/state-machine.cir` | no | yes | ngspice | The edges of `d_osc` are up to half a period off. In Ohmic they are at the phase of the integrated frequency |
| `table/combi_script.cir` | yes | yes | agree |  |
| `table/table-generator-b4-2d.sp` | yes | yes | agree by hand | The tables they write agree within 7e-6 A of 14 mA. The rest are vectors of a script, which the programs pad in different ways |
| `table/table-generator-b4-3d.sp` | yes | yes | agree by hand | The tables they write agree within 7e-6 A of 14 mA. The rest are vectors of a script, which the programs pad in different ways |
| `table/table-generator-q-2d.sp` | yes | yes | agree by hand | The tables they write agree within 7e-6 A of 14 mA. The rest are vectors of a script, which the programs pad in different ways |
| `table/table-model-bip-2d-1-oc.sp` | no | no | nothing | A part of a netlist, a script without a circuit, or a test of messages |
| `table/table-model-bip-2d-1.sp` | yes | yes | agree |  |
| `table/table-model-bip-2d-2.sp` | yes | yes | both | Time steps at steep edges. With `reltol=1e-5` or steps of a fifth both agree within 1 % |
| `table/table-model-man-2d-1.sp` | yes | yes | agree |  |
| `table/table-model-man-3d-1.sp` | yes | yes | agree |  |
| `table/table-model-mos-2d-2-oc.sp` | no | no | nothing | A part of a netlist, a script without a circuit, or a test of messages |
| `table/table-model-mos-2d-2.sp` | yes | yes | agree |  |
| `table/table-model-mos-2d-3.sp` | yes | yes | both | The ring rests at its balance in Ohmic, with a warning, and swings up from the tolerances of ngspice. With `.ic` both oscillate |
| `table/table-model-mos-2d-4.sp` | yes | yes | agree |  |
| `table/table-model-mos-3d-2.sp` | yes | yes | agree |  |
| `table/table-model-mos-3d-3.sp` | yes | yes | both | The ring rests at its balance in Ohmic, with a warning, and swings up from the tolerances of ngspice. With `.ic` both oscillate |
| `table/table-model-mos-3d-4.sp` | yes | yes | agree |  |
| `table/table-model-mos-3d-5.sp` | yes | yes | both | The ring rests at its balance in Ohmic, with a warning, and swings up from the tolerances of ngspice. With `.ic` both oscillate |
| `transmission_lines/cpline_ac.cir` | yes | yes | agree |  |
| `transmission_lines/cpline_tran.cir` | yes | yes | ngspice | Up to 93 mV off after the edges against the exact solution of this line without losses, Ohmic 0.04 mV |
| `transmission_lines/cpmline_ac.cir` | yes | yes | ngspice | Impedances and permittivity of `cpmlin` with `model=0` do not fit the paper they are from; see the differences |
| `transmission_lines/mlin.cir` | yes | yes | agree |  |
| `transmission_lines/mlin_tran.cir` | yes | yes | both | Edges of 10 ps with steps of 10 ps. With steps of 1 ps the levels between the edges agree within 0.02 %, and the edges within 1 ps |
| `various/analog_models1_transient.sp` | yes | yes | agree |  |
| `various/astate.cir` | yes | yes | agree |  |
| `various/astate_pulse.cir` | yes | yes | ngspice | Its `astate` gives 0 V at 1 and 2 ns, though the input has had the same value since the start. All later values agree |
| `various/filesource-test.sp` | yes | yes | agree |  |
| `various/pwlts1.cir` | yes | yes | agree |  |
| `various/ro_nand_digi.cir` | yes | yes | ngspice | A bridge switches at the end of a time step instead of at the threshold |
| `various/simple-diode.cir` | no | yes | ohmic lacks | d1: model `a`: unknown parameter `ron` |
| `various/vswitch-test-lin.cir` | yes | yes | agree |  |
| `various/vswitch-test-log.cir` | yes | yes | agree |  |
| `various/x_fer.cir` | yes | yes | agree |  |
| `various/xspice_c1.cir` | yes | no | agree |  |
| `various/xspice_c2.cir` | yes | no | agree |  |
| `various/xspice_c3.cir` | yes | yes | ngspice | A bridge switches at the end of a time step instead of at the threshold |
| `verilator/555.cir` | no | yes | ohmic lacks | the model type `d_cosim` is not supported: it loads machine code, which Ohmic never does for a netlist; `.hdl "file.v"` and an `N` element read the Verilog ... |
| `verilator/555.shared` | no | no | nothing | A part of a netlist without its library |
| `verilator/adc.cir` | no | yes | ohmic lacks | the model type `d_cosim` is not supported: it loads machine code, which Ohmic never does for a netlist; `.hdl "file.v"` and an `N` element read the Verilog ... |
| `verilator/adc.shared` | no | no | nothing | A part of a netlist without its library |
| `verilator/delay.cir` | no | yes | ohmic lacks | the model type `d_cosim` is not supported: it loads machine code, which Ohmic never does for a netlist; `.hdl "file.v"` and an `N` element read the Verilog ... |
| `verilator/pwm.cir` | no | yes | ohmic lacks | the model type `d_cosim` is not supported: it loads machine code, which Ohmic never does for a netlist; `.hdl "file.v"` and an `N` element read the Verilog ... |

## tests/bsim1

| Netlist | Ohmic | ngspice | Results | Cause |
| --- | --- | --- | --- | --- |
| `test.cir` | yes | yes | ngspice | `gmin` acts twice at each bulk junction, which doubles bulk currents of 1e-11 A. The drain currents agree |

## tests/bsim2

| Netlist | Ohmic | ngspice | Results | Cause |
| --- | --- | --- | --- | --- |
| `test.cir` | yes | yes | ngspice | `gmin` acts twice at each bulk junction, which doubles bulk currents of 1e-11 A. The drain currents agree |

## tests/bsim3soidd

| Netlist | Ohmic | ngspice | Results | Cause |
| --- | --- | --- | --- | --- |
| `RampVg2.cir` | yes | yes | ngspice | `debug=-1` of the model changes the currents of a transient. Without it all agree within 0.1 % |
| `inv2.cir` | yes | yes | agree |  |
| `ring51.cir` | yes | no | both | Time steps of an oscillator. With steps of 5 ps and `reltol=1e-5` the periods with PD are 1.55823 and 1.55825 ns; as it is, Ohmic has 1.58 and ngspice 1.62 |
| `t3.cir` | yes | yes | agree |  |
| `t4.cir` | yes | yes | agree |  |
| `t5.cir` | yes | yes | agree |  |

## tests/bsim3soifd

| Netlist | Ohmic | ngspice | Results | Cause |
| --- | --- | --- | --- | --- |
| `RampVg2.cir` | yes | yes | ngspice | `debug=-1` of the model changes the currents of a transient. Without it all agree within 0.1 % |
| `inv2.cir` | yes | yes | agree |  |
| `ring51.cir` | yes | no | both | Time steps of an oscillator. With steps of 5 ps and `reltol=1e-5` the periods with PD are 1.55823 and 1.55825 ns; as it is, Ohmic has 1.58 and ngspice 1.62 |
| `t3.cir` | yes | yes | agree |  |
| `t4.cir` | yes | yes | agree |  |
| `t5.cir` | yes | yes | agree |  |

## tests/bsim3soipd

| Netlist | Ohmic | ngspice | Results | Cause |
| --- | --- | --- | --- | --- |
| `RampVg2.cir` | yes | yes | ngspice | `debug=-1` of the model changes the currents of a transient. Without it all agree within 0.1 % |
| `inv2.cir` | yes | yes | agree |  |
| `ring51.cir` | yes | no | both | Time steps of an oscillator. With steps of 5 ps and `reltol=1e-5` the periods with PD are 1.55823 and 1.55825 ns; as it is, Ohmic has 1.58 and ngspice 1.62 |
| `t3.cir` | yes | yes | agree |  |
| `t4.cir` | yes | yes | ngspice | The contact at the fifth node of the transistor has no effect. Ohmic gives the values of the reference in `t4.out` |
| `t5.cir` | yes | yes | agree |  |

## tests/filters

| Netlist | Ohmic | ngspice | Results | Cause |
| --- | --- | --- | --- | --- |
| `lowpass.cir` | yes | yes | agree |  |

## tests/general

| Netlist | Ohmic | ngspice | Results | Cause |
| --- | --- | --- | --- | --- |
| `diffpair.cir` | yes | no | ngspice | `.sens` by `area`, `bf`, `rb` and `temp` contradicts its own operating points: 0.135 instead of 4.685 for `area`. Those of Ohmic agree with them |
| `fourbitadder.cir` | yes | yes | agree |  |
| `mosamp.cir` | yes | yes | both | Time steps at steep edges. With `reltol=1e-5` or steps of a fifth both agree within 1 % |
| `mosmem.cir` | yes | no | agree |  |
| `rc.cir` | yes | yes | agree |  |
| `rca3040.cir` | yes | no | both | Time steps at steep edges. With `reltol=1e-5` or steps of a fifth both agree within 1 % |
| `rtlinv.cir` | yes | no | agree |  |
| `schmitt.cir` | yes | yes | both | Time steps at steep edges. With `reltol=1e-5` or steps of a fifth both agree within 1 % |

## tests/hfet

| Netlist | Ohmic | ngspice | Results | Cause |
| --- | --- | --- | --- | --- |
| `id_vgs.cir` | yes | yes | agree |  |
| `inverter.cir` | yes | yes | ngspice | Its operating point has an output of -0.28 V and no current, though its own load transistor carries 0.55 mA there. With `.nodeset v(3)=1.95 v(4)=0.2` it finds that of Ohmic, 1.956 V |

## tests/jfet

| Netlist | Ohmic | ngspice | Results | Cause |
| --- | --- | --- | --- | --- |
| `jfet_vds-vgs.cir` | yes | yes | agree |  |

## tests/mes

| Netlist | Ohmic | ngspice | Results | Cause |
| --- | --- | --- | --- | --- |
| `subth.cir` | yes | yes | agree |  |

## tests/mesa

| Netlist | Ohmic | ngspice | Results | Cause |
| --- | --- | --- | --- | --- |
| `mesa-12.cir` | yes | too slow | ngspice lacks | Finds no end within 900 s. Ohmic runs it |
| `mesa.cir` | yes | yes | agree |  |
| `mesa11.cir` | yes | yes | agree |  |
| `mesa12.cir` | yes | too slow | ngspice lacks | Finds no end within 900 s |
| `mesa13.cir` | yes | no | agree |  |
| `mesa14.cir` | yes | yes | agree |  |
| `mesa15.cir` | yes | yes | agree |  |
| `mesa21.cir` | yes | no | agree |  |
| `mesgout.cir` | yes | yes | ngspice | `lambdahf` changes the output conductance twice as much as it should and the transconductance half as much. With `lambdahf=0` all agree within 1e-5 |
| `mesinv.cir` | yes | yes | agree |  |
| `mesosc.cir` | yes | yes | both | Time steps of an oscillator. With steps of 0.5 ps and `reltol=1e-5` the periods are 881.6 and 881.4 ps |

## tests/mos6

| Netlist | Ohmic | ngspice | Results | Cause |
| --- | --- | --- | --- | --- |
| `mos6inv.cir` | yes | yes | both | Time steps at steep edges. With `reltol=1e-5` or steps of a fifth both agree within 1 % |
| `simpleinv.cir` | yes | yes | agree |  |

## tests/polezero

| Netlist | Ohmic | ngspice | Results | Cause |
| --- | --- | --- | --- | --- |
| `filt_bridge_t.cir` | yes | yes | agree |  |
| `filt_multistage.cir` | yes | yes | agree |  |
| `filt_rc.cir` | yes | yes | agree |  |
| `pz2.cir` | yes | yes | agree |  |
| `pzt.cir` | yes | yes | agree |  |
| `simplepz.cir` | yes | yes | agree |  |

## tests/regression

| Netlist | Ohmic | ngspice | Results | Cause |
| --- | --- | --- | --- | --- |
| `func/func-1.cir` | yes | yes | agree |  |
| `lib-processing/ex1a.cir` | yes | yes | agree |  |
| `lib-processing/ex1b.cir` | yes | yes | agree |  |
| `lib-processing/ex2a.cir` | yes | yes | agree |  |
| `lib-processing/ex3a.cir` | yes | yes | agree |  |
| `lib-processing/scope-1.cir` | yes | yes | agree |  |
| `lib-processing/scope-2.cir` | yes | yes | agree |  |
| `lib-processing/scope-3.cir` | yes | yes | agree |  |
| `misc/ac-zero.cir` | yes | yes | agree |  |
| `misc/alter-vec.cir` | yes | yes | agree |  |
| `misc/asrc-tc-1.cir` | yes | yes | agree |  |
| `misc/asrc-tc-2.cir` | yes | yes | agree |  |
| `misc/bugs-1.cir` | yes | yes | agree |  |
| `misc/bugs-2.cir` | yes | yes | agree |  |
| `misc/convergence.cir` | yes | yes | agree |  |
| `misc/dollar-1.cir` | yes | yes | agree by hand | The program prints the same lines |
| `misc/empty-1.cir` | no | yes | ohmic lacks | empty-1.cir:11: there is no circuit |
| `misc/if-elseif.cir` | yes | yes | agree |  |
| `misc/log-functions-1.cir` | yes | yes | agree |  |
| `misc/resume-1.cir` | yes | yes | agree |  |
| `misc/test-noise-2.cir` | yes | yes | agree |  |
| `misc/test-noise-3.cir` | yes | yes | agree |  |
| `model/binning-1.cir` | yes | yes | agree |  |
| `model/instance-defaults.cir` | yes | yes | agree |  |
| `model/special-names-1.cir` | yes | yes | agree |  |
| `parser/bxpressn-1.cir` | yes | yes | agree |  |
| `parser/minus-minus.cir` | yes | yes | agree |  |
| `parser/xpressn-1.cir` | yes | yes | agree |  |
| `parser/xpressn-2.cir` | yes | yes | agree |  |
| `parser/xpressn-3.cir` | yes | yes | agree |  |
| `pipe/alter-1.cir` | no | no | nothing | A part of a netlist, a script without a circuit, or a test of messages |
| `pz/ac-resistance.cir` | yes | yes | agree |  |
| `sens/sens-ac-1.cir` | yes | yes | agree |  |
| `sens/sens-ac-2.cir` | yes | yes | agree |  |
| `sens/sens-dc-1.cir` | no | yes | agree |  |
| `sens/sens-dc-2.cir` | yes | yes | agree |  |
| `subckt-processing/global-1.cir` | yes | yes | agree |  |
| `subckt-processing/model-scope-5.cir` | yes | yes | agree |  |
| `temper/temper-1.cir` | yes | yes | agree |  |
| `temper/temper-2.cir` | yes | yes | agree |  |
| `temper/temper-3.cir` | yes | yes | agree |  |
| `temper/temper-res-1.cir` | yes | yes | agree |  |

## tests/resistance

| Netlist | Ohmic | ngspice | Results | Cause |
| --- | --- | --- | --- | --- |
| `res_array.cir` | no | no | ngspice | Gives a resistor without width an infinite resistance, silently. Ohmic refuses it |
| `res_partition.cir` | yes | yes | agree |  |
| `res_simple.cir` | yes | yes | agree |  |

## tests/sensitivity

| Netlist | Ohmic | ngspice | Results | Cause |
| --- | --- | --- | --- | --- |
| `diffpair.cir` | yes | yes | ngspice | `.sens` by `area`, `bf`, `rb` and `temp` contradicts its own operating points: 0.135 instead of 4.685 for `area`. Those of Ohmic agree with them |

## tests/transient

| Netlist | Ohmic | ngspice | Results | Cause |
| --- | --- | --- | --- | --- |
| `fourbitadder.cir` | yes | yes | agree |  |

## tests/transmission

| Netlist | Ohmic | ngspice | Results | Cause |
| --- | --- | --- | --- | --- |
| `cpl3_4_line.cir` | yes | yes | ngspice | Its line `cpl` is 67 mV of 5 V off against the inverse Laplace transform at any tolerance, Ohmic 15 mV |
| `cpl_ibm2.cir` | yes | yes | ngspice | Its line `cpl` is 4.9 mV of 35 mV off against exact sections, Ohmic 0.6 mV |
| `ltra1_1_line.cir` | yes | yes | ngspice | Its line `ltra` is 0.13 V off against exact sections, Ohmic 6.4 mV |
| `ltra2_2_line.cir` | yes | yes | ngspice | Its line `ltra` is 0.21 V off against exact sections, and 0.06 V with `reltol=1e-4`; Ohmic 3.5 mV |
| `txl1_1_line.cir` | yes | yes | ngspice | Its line `txl` is an approximation. Against the exact line it is 0.49 V of 5 V off, Ohmic 5 mV |
| `txl2_3_line.cir` | yes | yes | ngspice | Its line `txl` is an approximation. Against the exact line it is 1.8 V of 5 V off, Ohmic 0.01 V |

## tests/vbic

| Netlist | Ohmic | ngspice | Results | Cause |
| --- | --- | --- | --- | --- |
| `CEamp.cir` | yes | yes | agree |  |
| `FG.cir` | yes | too slow | ngspice | The `pnp` transistor with `td` is not the mirror image of the `npn` one: ten times too much current, and no end above 0.6 V. Without `td` both agree within 1e-4 |
| `FO.cir` | yes | yes | agree |  |
| `diffamp.cir` | yes | no | ngspice lacks | Finds no operating point: "timestep too small". Ohmic runs it |
| `noise_scale_test.cir` | yes | no | ngspice | `inoise_total` is not the integral of its own spectrum; see the differences. The spectra agree |
| `temp.cir` | yes | yes | agree |  |

## tests/xspice

| Netlist | Ohmic | ngspice | Results | Cause |
| --- | --- | --- | --- | --- |
| `digital/d_ram.cir` | yes | yes | agree |  |
| `digital/d_source.cir` | yes | yes | agree |  |
| `digital/d_state.cir` | yes | yes | agree |  |
