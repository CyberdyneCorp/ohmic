# ohmic-extract

Finds the devices and wires in a chip layout (GDSII, OASIS) and writes them as a SPICE netlist, for the comparison with the schematic (LVS).
It knows the processes SKY130, GF180MCU and IHP SG13G2, and others by a file that says what their layers are.

This crate is a part of [Ohmic](https://github.com/CyberdyneCorp/ohmic), a circuit simulator that reads SPICE netlists.
Its library interface is [`ohmic-session`](https://crates.io/crates/ohmic-session), and the program is
[`ohmic`](https://crates.io/crates/ohmic).

Ohmic is young: before a chip is made, check it with a second program, such as Magic or KLayout.

Licensed under MIT or Apache-2.0, at your option.
