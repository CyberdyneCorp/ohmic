# ohmic-capi

The interface for C and C++ of [Ohmic](https://github.com/CyberdyneCorp/ohmic), a circuit simulator that reads SPICE netlists.

It runs analyses and sweeps, passes rows on while they are computed, checks specifications, and compares layouts with their schematics.

`cargo build --release -p ohmic-capi` in a copy of the repository makes a shared and a static library. The headers are `include/ohmic.h` for C99 and
`include/ohmic.hpp` for C++20. The [guide](https://cyberdynecorp.github.io/ohmic/docs/library/c/) has complete programs, and shows how CMake, pkg-config or a plain
compiler finds the library. The [design](DESIGN.md) says who owns what, and why the `unsafe` code of this crate is sound.

Programs in Rust use [`ohmic-session`](https://crates.io/crates/ohmic-session) instead.

Ohmic is young: check results that matter with a second simulator.

Licensed under MIT or Apache-2.0, at your option. The library also contains the crates `ohmic-bsim`, `ohmic-hicum` and `ohmic-hisim`, whose models come from others: their
notices have to stay with every copy of the library. See [the licences of what it contains](THIRD-PARTY.md).
