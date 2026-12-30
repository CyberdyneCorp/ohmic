# ohmic-liberty

Characterises logic cells: delays, slopes, energies, capacitances, leakage and the times that flip-flops and latches need, as a Liberty file. Also
reads such files and compares them.

This crate is a part of [Ohmic](https://github.com/CyberdyneCorp/ohmic), a circuit simulator that reads SPICE netlists.
Its library interface is [`ohmic-session`](https://crates.io/crates/ohmic-session), and the program is
[`ohmic`](https://crates.io/crates/ohmic). The [guide](https://cyberdynecorp.github.io/ohmic/docs/guide/characterization/) shows
`ohmic characterize` and `ohmic compare-lib`.

Ohmic is young: check results that matter with a second simulator.

Licensed under MIT or Apache-2.0, at your option.
