# Foundry models

The model libraries of three open PDKs load as they are: SkyWater SKY130, GlobalFoundries GF180MCU and [IHP
SG13G2](#ihp-sg13g2). The transistors of the first two are [BSIM4 models in bins](netlist.md#models-in-bins), those of
the third are PSP103 in Verilog-A. Ohmic does not contain a PDK. All can be used under the Apache License 2.0; read
the licence that comes with yours.

## A library in a netlist

Install the PDK, for instance with [ciel](https://github.com/fossi-foundation/ciel), and name a section of its library,
which is a corner of the process:

```spice
Inverter of SKY130
.lib "/pdk/sky130A/libs.tech/ngspice/sky130.lib.spice" tt
Xn out in 0   0   sky130_fd_pr__nfet_01v8 w=0.65 l=0.15 ad=0.19 as=0.19 pd=1.88 ps=1.88
Xp out in vdd vdd sky130_fd_pr__pfet_01v8 w=1    l=0.15 ad=0.29 as=0.29 pd=2.58 ps=2.58
Vdd vdd 0 1.8
Vin in 0 0
.dc Vin 0 1.8 10m
.end
```

```spice
Transistor of GF180MCU
.include "/pdk/gf180mcuD/libs.tech/ngspice/design.ngspice"
.lib "/pdk/gf180mcuD/libs.tech/ngspice/sm141064.ngspice" typical
Xn d g 0 0 nfet_03v3 w=0.85u l=0.28u ad=0.25p as=0.25p pd=2.28u ps=2.28u
Vd d 0 3.3
Vg g 0 1
.op
.end
```

- **Transistors are subcircuits**, so their names start with `X`.
- **Sizes** of SKY130 are in micrometres, because its library sets [`.option scale=1u`](netlist.md#settings). Those of
  GF180MCU are in metres and need their `u`.
- **Schematics** that Xschem draws with these kits run as they are, see [Schematics](schematics.md#design-kits).
- **Dialect:** `ohmic run -d ngspice-hs`, or `set ngbehavior=hsa` in `.spiceinit`, does what the PDKs advise for ngspice. The default works as well for transistors with one finger.
  The hspice [dialect](dialects.md) reads both libraries too, but starts at 25 °C.
- **Fingers:** with `nf` above 1, take that dialect or add [`.option wnflag=1`](netlist.md#models-in-bins). The bin then follows from the width of
  one finger, as in ngspice with `set ngbehavior=hsa`, which the PDKs advise. Without it, transistors with fingers get
  another bin and wrong currents. The RF transistors of SKY130 have two to eight.
- **Corners** are `tt ss ff sf fs` for SKY130 and `typical ss ff sf fs` for GF180MCU, which has resistors, capacitors,
  diodes and bipolar transistors in further sections, such as `res_typical`. `sky130A/libs.tech/combined` has a second
  library of SKY130, which loads twice as fast. Its models are other ones and give other currents.
- **Mismatch** is off by default in both.
- **`efuse` of GF180MCU** is already part of its corners. Naming the section again is an error, because the corners take it
  from a copy of the file. ngspice ignores the second definition.

## Corners and mismatch in one run

A [specification](specifications.md) runs one netlist in several corners and compares its measurements with limits:

```text
.netlist inverter.cir
.corner typical
.corner slow lib tt=ss
.corner fast lib tt=ff
.condition temper=-40,27,125 supply=1.62,1.8,1.98
.limit rise max=120p unit=s
```

For an inverter in SKY130 these are 27 conditions, which take 1.4 s with 4 threads. The rise is slowest in the slow corner at -40 °C and 1.62 V, with 131.4 ps,
as in ngspice. With `.corner mismatch lib tt=tt_mm` and `.samples 200`, every transistor gets random values of its own.

The text of the library stays in memory once for each set of sections, which took 850 MB for these three corners.

## Logic cells

The PDKs ship Liberty files of their logic cells, for some corners. `ohmic characterize` makes such files for any corner from the netlists and models of the PDK, and
[a comparison with the shipped ones](characterization.md#compared-with-the-open-pdks) says how well they agree.

## Agreement with ngspice

`tools/compare_pdk.py` runs an installed PDK in Ohmic and ngspice 47:

```sh
NGSPICE=ngspice-47/bin/ngspice just compare-pdk ~/pdk/sky130A
```

The largest differences between both, for the 1.8 V transistors of SKY130 and the 3.3 V transistors of GF180MCU:

| | SKY130 | GF180MCU |
| --- | --- | --- |
| Transistors at the typical corner | 180 n, 108 p | 16 n, 16 p |
| Transistors at 5 corners and -40, 27, 125 °C | 6 n, 6 p | 6 n, 6 p |
| Currents of the terminals, at 5 bias points | 8.8e-5, at 1e-13 A | 2.1e-8 |
| Conductances | 2.4e-7 | 2.8e-4 |
| Capacitances | 9.4e-4 | 6.7e-4 |
| Noise of the drain current at 1 kHz and 1 GHz | 3.0e-3, at 1 GHz | 3.6e-7 |
| Drain current on the output curves | 4.8e-12 | 5.5e-10 |
| Transfer curve of an inverter | 1.4e-6 of the range | 2.0e-6 |
| Response of an inverter to a pulse | 6.5e-5 of the range | 3.7e-4 |
| Period of a ring of 11 inverters, at 5 corners | 7.4e-4 | 3.5e-6 |

- **Currents and noise** are relative to their own value, but at least 0.1 pA and 1e-30 A²/Hz.
- **Conductances and capacitances** are relative to the largest one of the transistor, but at least 0.1 nS and 1 aF. Small
  ones can be far off relative to themselves, by 1.7 times their value at 5 aF, where ngspice does
  [not take the exact derivatives](differences-from-ngspice.md#different-results). The program shows these, too.
- **The period of the ring** differs because both programs choose their own time steps, with `reltol=1e-4`. With `reltol=1e-5` and steps of at most 1 ps, the largest difference for SKY130, at the corner `ff`, falls from 1.3e-3 to 1.2e-5 over six periods.
- **SKY130** asks for `tnoimod=1`. In a netlist with an analysis of noise, the 1 mΩ that this [adds](differences-from-ngspice.md#different-results) at
  source and drain limits conductances to about 3e-13 S, which only shows when a transistor is switched off.
- **The noise at 1 GHz** differs most for the longest transistors, 45 µm. The substrate resistances of `rbodymod=1` make
  noise that reaches the drain through its capacitance by the bulk voltage, one of those that ngspice does not take
  exactly. Without `rbodymod`, a card of our own agrees to 4e-5 at this length.

Two things that this comparison does not contain make single transistors of SKY130 differ. In both, ngspice disagrees
with itself:

- **`nf` of 3, 6 or 7 with `sa`, `sb` and `sd`:** up to 1.2 % in current, because ngspice
  [counts a finger too many](differences-from-ngspice.md#different-results).
- **`m` on `special_nfet_01v8`:** ngspice 47 leaves it out unless a transistor of another type in the netlist has an `m`,
  too. Ohmic always counts it.

ngspice was started with `set ngbehavior=hsa`, as the PDKs advise. Statistical sections and mismatch were not compared,
because the random numbers differ.

### Other devices

Each subcircuit of the libraries was also run once in both programs, for an operating point and `.ac` at 1 MHz:

| | SKY130 | GF180MCU |
| --- | --- | --- |
| Subcircuits | 372 | 71 |
| Run in both programs | 144 | 62 |
| Fail in both: not in the section that was used, or not with the size that was tried | 226 | 9 |
| Fail only in Ohmic | 2 | 0 |

The currents of a device agree to 1e-3 of its largest one, or to 1e-13 A, except for these, all of which come from
[differences](differences-from-ngspice.md#different-results) that Ohmic keeps:

- **Diodes of SKY130, and what contains them,** such as `res_generic_pd` and the 20 V transistors: up to 0.8 % in
  capacitance and 2 % in forward current. The cards have `tref=30` with `tlevc=1`, and no `ns`.
- **`res_high_po_*` of SKY130:** up to 0.3 % in `.ac`, from the slope of a cube of a negative number.
- **Bipolar transistors of GF180MCU:** 0.6 to 4.4 % in `.ac`.

When this table was made, two of SKY130 ran only in ngspice:

- **`res_high_po`**, the resistor of any width, runs now. Its card has parameters of a nonlinear resistor, such as `sw_et`, `p2` and `q2`. Both programs leave them out with a message and compute a linear one:
  1 µm by 5 µm at 1 V carry 509.08 µA in both.
- **`diode_pw2nd` without a size.** Its default area is zero, which is an error. With `a=` it runs.

## IHP SG13G2

The models of IHP's open 130 nm process are in [Verilog-A](verilog-a.md): PSP103, VBIC 1.3, R3, MOSVAR and two capacitors.
ngspice loads them as compiled `.osdi` files. Ohmic reads [their sources](verilog-a.md#compiled-models) in the folder `verilog-a` of the kit, so a netlist with `pre_osdi`, or with the `.spiceinit` of the kit, runs unchanged.
A new netlist can name the source with `.hdl`:

```spice
Inverter of SG13G2
.hdl "/pdk/ihp-sg13g2/libs.tech/verilog-a/psp103/psp103.va"
.lib "/pdk/ihp-sg13g2/libs.tech/ngspice/models/cornerMOSlv.lib" mos_tt
Xn out in 0   0   sg13_lv_nmos w=1u l=0.13u
Xp out in vdd vdd sg13_lv_pmos w=2u l=0.13u
Vdd vdd 0 1.2
Vin in 0 0
.dc Vin 0 1.2 10m
.end
```

- **Corners** are `mos_tt mos_ss mos_ff mos_sf mos_fs`, in `cornerMOSlv.lib` for 1.2 V and `cornerMOShv.lib` for 3.3 V.
- **A warning** says that `level=103.6` is rounded. ngspice drops the fraction without a word.
- **Statistical sections** such as `mos_tt_stat` draw random values, the same ones in every run. `ohmic sweep --monte-carlo` draws
  new ones. They were not compared with ngspice, whose random numbers differ.

These netlists have `pre_osdi $PDK_ROOT/$PDK/libs.tech/ngspice/osdi/...` in their script and ran unchanged in both programs, with `reltol=1e-6`. Each difference is the largest of the currents into the terminals, as a part
of the largest current:

| Device | Compiled models | Operating point | `.ac` at 1 MHz |
| --- | --- | --- | --- |
| `sg13_lv_nmos`, `sg13_lv_pmos`, `sg13_hv_nmos`, `sg13_hv_pmos` | `psp103` | below 2e-13 | the same |
| The same NMOS with `rfmode=1` | `psp103`, `psp103_nqs` | below 4e-14 | the same |
| `rsil`, `rhigh`, `rppd` | `r3_cmc` | the same | the same |
| `sg13_hv_svaricap` | `mosvar`, `psp103_nqs` | both 0 | the same |
| `sg13_moscap_n`, `sg13_moscap_p` | `psp103_nqs` | 2.7e-4, at 0.2 pA | 1e-8 |
| `cap_cmomi`, `cap_cmomf` | `cap_cmomi`, `cap_cmomf` | 8.9e-5, at 1 pA | 5e-9 |

Five netlists that others published, with `pre_osdi` and the cells of the kit, run as well: a phase detector, a charge pump, a divider, an oscillator and a whole phase-locked loop.

The largest differences to ngspice 47, from `tools/compare_pdk.py` and measured as [above](#agreement-with-ngspice):

| | 1.2 V | 3.3 V |
| --- | --- | --- |
| Sizes at the typical corner, for each polarity | 25 | 16 |
| Currents of the terminals | 5.0e-3, at 1.4 pA | 2.8e-4, at 3e-17 A |
| Conductances | 2.8e-4 | 1.4e-7 |
| Capacitances | 7.5e-15 | 6.6e-12 |
| Noise of the drain current at 1 kHz and 1 GHz | 4.0e-11 | 9.0e-11 |
| Drain current on the output curves | 6.0e-7 | 8.4e-4, at 0.1 pA |
| Transfer curve of an inverter | 2.9e-4 of the range | 5.0e-4 |
| Response of an inverter to a pulse | 2.2e-7 of the range | 5.0e-4 |
| Period of a ring of 11 inverters, at 5 corners | 7.8e-6 | 4.2e-6 |

Other parts of the kit, run once in both programs for an operating point and `.ac`:

- **Agree to 1e-3 or better:** the resistors, RF transistors, varactor, capacitors, Schottky diodes and `pnpMPA`. The standard cells
  `sg13g2_nand2_1`, `sg13g2_inv_4` and `sg13g2_dfrbp_1` agree within 67 uV.
- **`npn13G2` and its relatives:** the currents agree to 3.7e-5 at 27 °C. At 85 °C they differ by 0.84 %. In `.ac` they differ by a factor of 2.4, because ngspice takes
  self-heating with the wrong sign there.
- **Antenna diodes** differ by up to 3.4e-3 in `.ac`, and the ESD diodes `diodevdd_2kv` and `diodevss_2kv` by 4 % at 2 pA. The
  causes have not been examined.
- **`diodevdd_4kv` and `diodevss_4kv`** run as well: at 2 V and -1 V they carry 20 and 25 mA, the same as in ngspice within 1e-4. When they block, they differ by up to 0.3 pA.
- **Does not run in Ohmic:** `isolbox`, whose diode has the parameter `rsw`.

## After the layout

Netlists that Magic and KLayout extract, and the files of OpenRCX, have [a page of their own](layout.md).

## Time

One run each, on a desktop computer. The time contains the start of the program and the operating point:

| Library and transistors | Ohmic | ngspice 47 |
| --- | --- | --- |
| SKY130, 1 | 0.4 s | 10 s |
| SKY130, 1000 | 0.9 s | 14 s |
| SKY130, ring of 11 inverters for 25 ns | 1.1 s | 12 s |
| GF180MCU, 1 | 0.03 s | 0.04 s |
| GF180MCU, 1000 | 0.08 s | 0.34 s |
| SG13G2, 1 | 0.13 s | 0.07 s |
| SG13G2, 1000 | 0.74 s | 1.2 s |
| SG13G2, ring of 11 inverters | 3.8 to 4.4 s | 1.4 to 1.6 s |

Every SKY130 transistor brings its own copy of all bins of its type. Equal cards are therefore read once: 2000
transistors need 0.4 GB.

## Other PDKs

The model files in the source repository of SKY130, `skywater-pdk-libs-sky130_fd_pr`, do not load as a whole: one of them has
an `include` without its dot. ngspice 47 stops there as well. Installed PDKs have it repaired.
