# A logic cell for OpenROAD

A chip with a million gates is not simulated with its transistors. Somebody measures every kind of gate once, writes the delays into a table, and the other programs only look them up. After this lesson
you can make such a table of your own cells, and time a circuit with it in OpenROAD.

You need the [program](../../guide/getting-started.md) for this lesson.

## The cells

An inverter and a NAND gate, as subcircuits with their supplies as pins. The netlist has nothing else, no source and no analysis:

```spice file=process.lib
* A process made up for these lessons, in the range of 90 nm. Lengths are in metres.
.lib tt
.param vthn=0.30 vthp=-0.30 oxide=2.2n speed=1
.lib "process.lib" transistors
.endl
.lib ss
.param vthn=0.34 vthp=-0.34 oxide=2.3n speed=0.92
.lib "process.lib" transistors
.endl
.lib ff
.param vthn=0.26 vthp=-0.26 oxide=2.1n speed=1.08
.lib "process.lib" transistors
.endl

.lib transistors
.subckt nfet d g s b params: w=0.5u l=90n
M1 d g s b nch w={w} l={l} ad={w*0.25u} as={w*0.25u} pd={2*w+0.5u} ps={2*w+0.5u}
.ends
.subckt pfet d g s b params: w=1.25u l=90n
M1 d g s b pch w={w} l={l} ad={w*0.25u} as={w*0.25u} pd={2*w+0.5u} ps={2*w+0.5u}
.ends
.model nch nmos level=54 version=4.8 toxe={oxide} toxp={oxide-0.4n} dtox=0.4n ndep=1.8e18
+ vth0={vthn} u0={32m*speed} vsat=110k xj=60n lpe0=40n k1=0.42 k2=10m dvt0=1.2 dvt1=1.6 dsub=0.4
+ eta0=20m etab=-20m ua=0.6n ub=1.6e-18 uc=20p a0=1.2 ags=0.2 keta=-30m voff=-0.1 nfactor=1.4
+ pclm=0.8 rdsw=140 cgso=0.1n cgdo=0.1n cgsl=50p cgdl=50p cjs=1.1m cjsws=60p cjswgs=0.2n
.model pch pmos level=54 version=4.8 toxe={oxide+0.1n} toxp={oxide-0.4n} dtox=0.5n ndep=1.4e18
+ vth0={vthp} u0={9m*speed} vsat=90k xj=60n lpe0=40n k1=0.4 k2=-10m dvt0=1 dvt1=1.4 dsub=0.5
+ eta0=30m etab=-20m ua=1.2n ub=0.8e-18 uc=10p a0=1.1 ags=0.3 keta=-10m voff=-0.11 nfactor=1.5
+ pclm=0.9 rdsw=260 cgso=0.1n cgdo=0.1n cgsl=50p cgdl=50p cjs=1.2m cjsws=70p cjswgs=0.2n
.endl
```

```spice file=cells.sub
* Two logic cells from the transistors of the process
.lib "process.lib" tt
.subckt INV A Y VDD VSS
Xp Y A VDD VDD pfet w=1.25u l=90n
Xn Y A VSS VSS nfet w=0.5u  l=90n
.ends
.subckt NAND2 A B Y VDD VSS
Xpa Y A VDD VDD pfet w=1.25u l=90n
Xpb Y B VDD VDD pfet w=1.25u l=90n
Xna Y A n   VSS nfet w=1u l=90n
Xnb n B VSS VSS nfet w=1u l=90n
.ends
```

## What to measure

How long a gate takes depends on two things: how slowly its input rises or falls, the **slope**, and the capacitance at its output, the **load**. A second file asks for every combination of three each:

```text file=cells.char
.title Two cells of the process of the lessons
.library lesson
.netlist cells.sub
.corner typical
.corner slow VDD=1.08 temper=125 lib tt=ss

.supply VDD=1.2 VSS=0
* Slopes at the inputs, and loads at the outputs
.table slopes=10p,50p,200p loads=1f,5f,25f

.cell INV   area=1   out Y="!A"
.cell NAND2 area=1.5 out Y="!(A & B)"
```

The function in `.cell`, such as `!(A & B)`, is what the gate should do. Ohmic checks it before it measures the cell, so a wrong netlist gives an error and not a wrong table.

```sh
ohmic characterize cells.char --corner typical -o typical.lib
ohmic characterize cells.char --corner slow -o slow.lib
```

Each takes less than a second. The result is a **Liberty file**, the form that all programs for digital chips read. It begins with units and thresholds, and then has the tables. This is the one for the rising output of `INV`:

```text
cell_rise (delay_3x3) {
  index_1 ("0.01, 0.05, 0.2");
  index_2 ("0.001, 0.005, 0.025");
  values ( \
    "0.01240661, 0.02259896, 0.07101582", \
    "0.02234349, 0.03701735, 0.08590224", \
    "0.03770432, 0.06510828, 0.1416534" \
  );
}
```

`index_1` are the slopes in nanoseconds, `index_2` the loads in picofarads. Each row is a slope.

## How much slower is the slow corner?

```sh
ohmic compare-lib slow.lib typical.lib --cell INV --brief
```

```text
INV
  * cell_leakage_power         cell      1 points  typical 512.8 %  largest +512.8 %  579.457 pW, not 94.5569 pW
  * leakage_power              all       2 points  typical 517.5 %  largest +567.5 %  571.865 pW, not 85.6704 pW
  * capacitance                A         1 points  typical   7.4 %  largest   -7.4 %  2.93664 fF, not 3.17027 fF
  * rise_capacitance           A         1 points  typical   7.4 %  largest   -7.4 %  2.93659 fF, not 3.17034 fF
  * fall_capacitance           A         1 points  typical   7.4 %  largest   -7.4 %  2.93669 fF, not 3.17019 fF
    max_transition             A         1 points  typical   0.0 %  largest   +0.0 %  200 ps, not 200 ps
    max_capacitance            Y         1 points  typical   0.0 %  largest   +0.0 %  25 fF, not 25 fF
  * cell_rise                  A -> Y    9 points  typical  70.7 %  largest  +89.2 %  134.363 ps, not 71.0158 ps, at slope 10 ps, load 25 fF
  * rise_transition            A -> Y    9 points  typical  57.8 %  largest  +92.3 %  172.305 ps, not 89.6003 ps, at slope 10 ps, load 25 fF
  * cell_fall                  A -> Y    9 points  typical  63.3 %  largest  +72.9 %  117.294 ps, not 67.8434 ps, at slope 10 ps, load 25 fF
  * fall_transition            A -> Y    9 points  typical  44.2 %  largest  +77.3 %  145.821 ps, not 82.2643 ps, at slope 10 ps, load 25 fF
  * rise_power                 A -> Y    9 points  typical  24.0 %  largest  -39.8 %  3.04282 fJ, not 5.05044 fJ, at slope 200 ps, load 1 fF
  * fall_power                 A -> Y    9 points  typical  42.0 %  largest -234.2 %  -864.586 aJ, not -258.736 aJ, at slope 200 ps, load 1 fF
  * rise_power + fall_power    A -> Y    9 points  typical  20.9 %  largest  -54.5 %  2.17824 fJ, not 4.79171 fJ, at slope 200 ps, load 1 fF
FAIL: 14 tables in 1 cell, 12 of them beyond what is allowed (*), 0 missing
```

Slow transistors, 1.08 V and 125 °C add 60 to 70 % to the usual delay, and the leakage is six times as large. The exit code is 3, as the files differ by more than 5 %. That is how a script notices that a new version of
the models has changed the cells.

## Use it in OpenROAD

[OpenROAD](https://github.com/The-OpenROAD-Project/OpenROAD) makes layouts of digital chips. Inside, the program OpenSTA adds the delays of the tables along each path. Here is a small circuit for it, an adder for two bits:

```verilog
// sum = a ^ b from four NAND gates, and carry = a & b
module half_adder (input a, input b, output sum, output carry);
  wire n1, n2, n3;
  NAND2 g1 (.A(a),  .B(b),  .Y(n1));
  NAND2 g2 (.A(a),  .B(n1), .Y(n2));
  NAND2 g3 (.A(n1), .B(b),  .Y(n3));
  NAND2 g4 (.A(n2), .B(n3), .Y(sum));
  INV   g5 (.A(n1), .Y(carry));
endmodule
```

OpenROAD also wants to know the size of each cell, in a LEF file. For real cells it comes from their layout. For a calculation of delays, one layer and the names of the pins are enough:

<details>
<summary>cells.lef</summary>

```text
VERSION 5.8 ;
BUSBITCHARS "[]" ;
DIVIDERCHAR "/" ;
UNITS
  DATABASE MICRONS 1000 ;
END UNITS
LAYER M1
  TYPE ROUTING ;
  DIRECTION HORIZONTAL ;
  PITCH 0.3 ;
  WIDTH 0.1 ;
END M1
MACRO INV
  CLASS CORE ;
  SIZE 1 BY 1 ;
  PIN A
    DIRECTION INPUT ;
    USE SIGNAL ;
  END A
  PIN Y
    DIRECTION OUTPUT ;
    USE SIGNAL ;
  END Y
  PIN VDD
    DIRECTION INOUT ;
    USE POWER ;
  END VDD
  PIN VSS
    DIRECTION INOUT ;
    USE GROUND ;
  END VSS
END INV
MACRO NAND2
  CLASS CORE ;
  SIZE 1.5 BY 1 ;
  PIN A
    DIRECTION INPUT ;
    USE SIGNAL ;
  END A
  PIN B
    DIRECTION INPUT ;
    USE SIGNAL ;
  END B
  PIN Y
    DIRECTION OUTPUT ;
    USE SIGNAL ;
  END Y
  PIN VDD
    DIRECTION INOUT ;
    USE POWER ;
  END VDD
  PIN VSS
    DIRECTION INOUT ;
    USE GROUND ;
  END VSS
END NAND2
END LIBRARY
```

</details>

This script, `time.tcl`, asks for the slowest path from `a` or `b` to an output. Each input has a slope of 50 ps, and each output a load of 5 fF:

```text
read_lef cells.lef
read_liberty typical.lib
read_verilog half_adder.v
link_design half_adder
create_clock -name clock -period 1
set_input_delay 0 -clock clock [all_inputs]
set_output_delay 0 -clock clock [all_outputs]
set_input_transition 0.05 [all_inputs]
set_load 0.005 [all_outputs]
report_checks -fields {slew cap} -digits 4
report_checks -through g2/Y -rise_to sum -fields {slew cap} -digits 4
```

`openroad -exit time.tcl` in OpenROAD 26Q4-4490 read our files without a warning. The first report, shortened:

```text
      Cap      Slew     Delay      Time   Description
   0.0080    0.0500    0.0000    0.0000 v b (in)
   0.0113    0.0546    0.0634    0.0634 ^ g1/Y (NAND2)
   0.0040    0.0256    0.0317    0.0951 v g3/Y (NAND2)
   0.0050    0.0326    0.0392    0.1342 ^ g4/Y (NAND2)
             0.0326    0.0000    0.1342 ^ sum (out)
```

## Is it true?

Here the same circuit has all its 18 transistors. `a` is 1, and `b` falls:

```spice deck
The half adder with all its transistors
.include "cells.sub"
Vdd vdd 0 1.2
Va  a   0 1.2
* 83.3 ps from 0 to 100 % are 50 ps from 20 to 80 %
Vb  b   0 pulse(1.2 0 0.2n 83.3p 83.3p 1n 2.2n)
X1  a  b  n1    vdd 0 NAND2
X2  a  n1 n2    vdd 0 NAND2
X3  n1 b  n3    vdd 0 NAND2
X4  n2 n3 sum   vdd 0 NAND2
X5  n1 carry    vdd 0 INV
C1  sum   0 5f
C2  carry 0 5f
.tran 1p 1n
.meas tran path trig v(b) val=0.6 fall=1 targ v(sum) val=0.6 rise=1
.meas tran first trig v(b) val=0.6 fall=1 targ v(n1) val=0.6 rise=1
.print tran v(b) v(n1) v(n3) v(sum)
.end
```

`sum` rises after 125 ps<!-- = path -->, and not after 134 ps. Look at the signals to see why. OpenSTA says that `g3` falls, but `v(n3)` stays at 1.2 V all the time: `b` is 0, and this alone holds the output of a NAND at 1.
The change goes through `g2`. A program that only adds delays does not know what the gates compute, and takes the longest way through the drawing. This is a **false path**.

The second report of the script asks for the way through `g2`. It says 128.8 ps, which is 3 % more than the transistors need. The slow corner has 226.4 ps in OpenSTA and 222.3 ps with transistors.

So the table is good, and the answer is on the safe side. What the program cannot know is which paths are ever used.

## With a real process

The netlists of the cells are in the PDK, and its layouts have been through OpenROAD many times. Ohmic made libraries of 31 cells of SKY130 and 24 of IHP SG13G2, and the whole flow, from Verilog to the wires, ran with them. The guide shows
[the numbers](../../guide/characterization.md#in-openroad), and also where our delays differ from those of the files that the PDKs ship.

[Characterizing logic cells](../../guide/characterization.md) has all statements, and flip-flops with their setup and hold times.

## Question

`g1` drives three inputs, and takes 63.4 ps with a slope of 50 ps. The table for a NAND has loads of 1, 5 and 25 fF. Where does the program find the value for the 11.3 fF of this net?

<details>
<summary>Answer</summary>

Between them. It draws a straight line from the value at 5 fF to the one at 25 fF. Delays are nearly straight over the load, so this works well, but a load or a slope outside of the table is a guess. Choose the table so that it contains all that
occurs in your chip: `max_transition` and `max_capacitance` in the file tell the other programs where it ends.

</details>
