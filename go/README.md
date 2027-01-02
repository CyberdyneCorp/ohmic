# Ohmic for Go

This package simulates circuits that are written as SPICE netlists, with the simulator [Ohmic](https://github.com/CyberdyneCorp/ohmic). It calls the library for C through cgo, which you build from source first: the
[guide](https://cyberdynecorp.github.io/ohmic/docs/library/go/) says how, and has complete programs. They are also in the folder `examples`.

It needs Go 1.24 or later. In a copy of the repository, `just go-ci` runs all checks.

Ohmic is young: check results that matter with a second simulator.

Licensed under MIT or Apache-2.0, at your option. Programs with the static library also contain models of others, whose
[notices](https://github.com/CyberdyneCorp/ohmic/blob/main/crates/ohmic-capi/THIRD-PARTY.md) have to stay with every copy.
