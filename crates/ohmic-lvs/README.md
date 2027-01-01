# ohmic-lvs

Compares the netlist of a layout with that of its schematic (LVS): the same devices, sizes and connections, whatever their names.

This crate is a part of [Ohmic](https://github.com/CyberdyneCorp/ohmic), a circuit simulator that reads SPICE netlists.
Its library interface is [`ohmic-session`](https://crates.io/crates/ohmic-session), and the program is
[`ohmic`](https://crates.io/crates/ohmic).

Ohmic is young: before a chip is made, check it with a second program, such as Netgen or KLayout.

Licensed under MIT or Apache-2.0, at your option.
