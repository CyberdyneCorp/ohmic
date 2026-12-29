# Origin and terms of the HiSIM models

HiSIM (Hiroshima University STARC IGFET Model) was developed by **Hiroshima University** and the
**Semiconductor Technology Academic Research Center (STARC)**. This crate acknowledges that work, as its terms ask.

The equations in this crate are derived from their C code, in the copy that ngspice 47 distributes. **They were
changed**: rewritten in Rust, divided into functions, and with derivatives by dual numbers in place of the written
ones. Hiroshima University, STARC and the ngspice team have not checked the result, and errors in it are not theirs.
No other code of ngspice is used.

| Version | Copyright notice of the original | Terms |
| --- | --- | --- |
| HiSIM2 2.8.0 | HiSIM (Hiroshima University STARC IGFET Model) Copyright (C) 2014 Hiroshima University & STARC. MODEL NAME : HiSIM ( VERSION : 2 SUBVERSION : 8 REVISION : 0 ) Date : 2014.6.5, released by Hiroshima University & Semiconductor Technology Academic Research Center (STARC) | [HiSIM2 Distribution Statement and Copyright Notice](LICENSES/HiSIM2.txt) |
| HiSIM_HV 2.2.0 | HiSIM (Hiroshima University STARC IGFET Model) Copyright (C) 2014 Hiroshima University & STARC. MODEL NAME : HiSIM_HV ( VERSION : 2 SUBVERSION : 2 REVISION : 0 ) Model Parameter 'VERSION' : 2.20 DATE : 2014.6.11, released by Hiroshima University & Semiconductor Technology Academic Research Center (STARC) | [HISIM_HV Distribution Statement and Copyright Notice](LICENSES/HiSIM_HV.txt) |

The files for transistors with a depletion layer in HiSIM2 name `HiSIM_HV` in their headers and carry the
statement with the date "June 2008 (revised October 2011)" and the names of Toshimasa Asahara, President of Hiroshima
University, Mitiko Miura-Mattausch, Professor at Hiroshima University, and Katsuhiro Shimohigashi, President and CEO of
STARC. Its terms are the same.

The terms allow use, change and redistribution. They forbid charging for the code of Hiroshima University and STARC
itself, ask that the documentation of a product acknowledges them, that these notices stay with every copy, and
exclude all warranties. Who distributes Ohmic with this crate has to keep this file and the folder `LICENSES`.

HiSIM_HV 1.2.4 has other terms, and nothing in this crate is taken from it.

Each file that is derived from their code names the original file and version in its first lines. All other files of
this crate are under the licence of Ohmic, MIT or Apache-2.0.
