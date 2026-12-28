# Models

A resistor has one number, a transistor a hundred. Nobody wants to write them in every line. After this lesson you can
read and change a model, know what happens to the numbers that are missing, and use files full of models.

## One model for many parts

```spice deck
Three diodes and two models
I1 0 a 10m
I2 0 b 10m
I3 0 c 10m
D1 a 0 small
D2 b 0 power
D3 c 0 small 10
.model small d(is=10f rs=1)
.model power d(is=1u  rs=20m n=1.05
+              cjo=300p)
.op
.end
```

<!-- slide rs of small in Ω: .model small d(is=10f rs=[0.1 to 10]) -->

`.model small d(...)` has the name that you choose, the **type**, and parameters. The elements name the model. Its
place in the file does not matter.

`v(a)` is 0.725 V<!-- = op v(a) --> and `v(b)` 0.250 V<!-- = op v(b) -->: a small silicon diode and a Schottky diode,
with one element and two sets of numbers.

`D3` has an **area** of 10 behind its model. That is like ten diodes side by side, each with a tenth of the current,
and `v(c)` is 0.656 V<!-- = op v(c) -->.

**By hand:** a diode has U = n · 25.86 mV · ln(I / `is`) + I · `rs`. For `D1`: 25.86 mV · ln(10 mA / 10 fA) =
714.5 mV, and 10 mV for `rs`. For `D3` both parts change: ln has a tenth of the current, 655 mV, and `rs` makes 1 mV.

## Types

| Type | Element | Is |
| --- | --- | --- |
| `d` | `D` | Diode, also Zener and Schottky |
| `npn` `pnp` | `Q` | Bipolar transistor |
| `njf` `pjf` | `J` | JFET |
| `nmos` `pmos` | `M` | MOSFET |
| `vdmosn` `vdmosp` | `M` | Power MOSFET |
| `sw` `csw` | `S` `W` | Switch |
| `r` `c` `l` | `R` `C` `L` | Parts with a size or a temperature |

The type must fit the element. `Q1 c b 0 small` with the diode above is an error that names both.

For MOSFETs, `level=` chooses among whole families of equations: 1 is simple enough for a calculation by hand, 54 is
[BSIM4](../../guide/netlist.md#bsim3-and-bsim4) with hundreds of parameters.

## What is missing

Every parameter has a **default**. `.model plain d` is a complete diode, with `is` = 10 fA, and also with `rs` = 0,
`cjo` = 0 and `tt` = 0: no resistance, no capacitance, no delay. Many defaults mean *this effect does not exist*. A
model of three numbers is right for a voltage and useless for a switching time.

```spice deck
A diode with and without its charge
V1 in 0 pulse(5 -5 1u 1n 1n 5u 10u)
R1 in a 1k
R2 in b 1k
D1 a  0 ideal
D2 b  0 real
.model ideal d(is=5n n=1.8)
.model real  d(is=5n n=1.8 cjo=20p tt=100n)
.tran 1n 2u
.meas tran quick trig v(in) val=0 fall=1 targ v(a) val=-2.5 fall=1
.meas tran slow  trig v(in) val=0 fall=1 targ v(b) val=-2.5 fall=1
.print tran v(a) v(b)
.end
```

<!-- slide Transit time in s: .model real d(is=5n n=1.8 cjo=20p tt=[10n to 500n]) -->

The source turns around at 1 us. The ideal diode blocks after 0.25 ns<!-- = quick -->. The other must first get rid of
the charge that `tt` stands for, and blocks after 70 ns<!-- = slow -->.

A parameter that a model does not have is an error, so a misspelled name does not go unnoticed. The
[reference](https://cyberdynecorp.github.io/ohmic/docs/reference/models/) lists all parameters with their defaults.

## Models in files

Models are collected in files. This one comes with the page:

```spice file=chip.lib
* The transistor of a small chip factory, as it may come out of the oven
.lib typical
.model nch nmos(vto=0.7 kp=100u)
.endl
.lib slow
.model nch nmos(vto=0.8 kp=85u)
.endl
.lib fast
.model nch nmos(vto=0.6 kp=115u)
.endl
```

```spice deck
The same circuit from a typical wafer
.lib "chip.lib" typical
VDD d 0 3
VG  g 0 2
M1  d g 0 0 nch w=10u l=1u
.op
.end
```

`.lib "chip.lib" typical` reads one **section** of the file, from `.lib typical` to `.endl`. The drain current is
845 uA, `i(vdd)` −845 uA<!-- = op i(vdd) -->. With `slow` it is −612 uA<!-- = op i(vdd) with .lib "chip.lib" slow -->.
A chip must work with all of these **corners**.

`.include "parts.lib"` inserts a whole file, as if you had typed it there. Use it for files without sections. A path
starts at the folder of the file in which the line stands.

**By hand:** in saturation I = `kp` / 2 · `w` / `l` · (Vgs − `vto`)², so 50 uA/V² · 10 · 1.3² V² = 845 uA, and for the
slow one 42.5 uA/V² · 10 · 1.2² V² = 612 uA.

## Cards of vendors

A model from a vendor looks like this one:

```spice
.MODEL XY4148 D (IS=2.52N RS=.568 N=1.752 BV=100 IBV=100U
+ CJO=4P M=.4 TT=20N MFG=VENDOR)
```

- `MFG` and similar words are notes for people. Ohmic says in a warning that they have no effect.
- `BV` tells that somebody thought about the breakdown. Look for what is *not* there: without `CJO` and `TT`, the
  vendor did not describe the speed.
- Two models of the same name are an error in Ohmic. Other programs take the first or the last one.

What comes as a `.subckt` in place of a `.model` is for the [next lesson](structure.md). How to test a downloaded part
is lesson 14 of Learn SPICE, [Models of vendors](../other-netlists.md).

## Try it

- Read the section `fast` of the file.
  <!-- try: circuit 3: with .lib "chip.lib" fast -->
- Change `vto` in the file itself, and run the netlist.
  <!-- try: circuit 3: in chip.lib: vto=0.7 -> vto=1 -->
- `.model mine ako:small d(rs=5)` makes a copy of `small` with another `rs`. Give it to `D3`.
  <!-- try: circuit 1: with D3 c 0 mine 10 and adding .model mine ako:small d(rs=5) -->

## Question

Two diodes have the same model and the same voltage. One is written with an area of 2. By how much do their currents
differ, and what is the difference to `m=2`?

<!-- ask Factor between the currents within 1 %: 2 -->

<details>
<summary>Answer</summary>

By a factor of 2 in both cases. The area scales the parameters that depend on it, `is`, `cjo` and `rs`. `m=2` puts two
complete parts in parallel. For a diode this is the same. For a MOSFET it is not quite: twice the width `w` has one
edge and one set of contacts, and `m=2` has two.

</details>
